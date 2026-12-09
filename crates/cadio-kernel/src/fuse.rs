//! One cellular boolean for every pair of solids.
//!
//! The pipeline is the classical one, and each stage states what it knows rather than guessing:
//!
//! * **Broad phase.** A [`Bvh`] over the two bodies' face boxes names the face pairs that can meet.
//! * **Pairwise intersection.** Each pair is classified and, where the surfaces cross, their bounded
//!   intersection is marched into branches. Coincident patches are recorded with their sense, not
//!   turned into a zero-length curve.
//! * **Imprinting.** Every face that a branch crosses is split in its own parameter plane by
//!   [`split_face`]; a face no branch reaches passes through whole.
//! * **Cell classification.** Each sub-face is a cell: an interior point names whether it lies inside,
//!   outside, or on the other body, and the operation keeps the cells it owns. Coincident cells are
//!   decided from their stated sense.
//! * **Assembly.** Kept cells are rebuilt into one body with sequential identities, shared vertices
//!   and shared edges — one edge per geometric rim, walked once each way — so the result is a closed
//!   manifold whose coedges still carry their pcurves (docs/adr/0035, docs/adr/0037).
//!
//! Nothing here depends on the order a hash table would give: faces are visited in their own order,
//! edges are matched by geometry in creation order, and every identity is minted by one [`Builder`].
//!
//! **Closure.** A cell decomposition is only as good as the cells it can state. This build splits a
//! sphere's dome across the rim a march states, periodic faces across their seams, partial-overlap
//! coincident faces per post-split sub-face, and solids cut by sheets, and its assembled result is
//! returned only when the geometric validator accepts it.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    PCurve, Point2, Point3, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, TopologyJournal,
    Vector3, Vertex,
};

use crate::capability::{BooleanOperation, Capability};
pub use crate::cellular_partition::{
    CellOrigin, CellSheet, CellVolume, CellWire, CellularPartitionResult, SelectiveKeepRule,
    partition_mixed_bodies, select_cells,
};
use crate::classify::{
    PointLocation, TangentCellClass, classify_point, classify_tangent_junction,
    sample_interior_point,
};
use crate::error::KernelError;
use crate::face_split::{SplitCurve, split_face};
use crate::pcurve;
use crate::spatial::{Aabb3, Bvh};
use crate::ssi::{SsiOutcome, intersect_surfaces};
use crate::surface_eval::SurfaceEval;
use crate::tessellate;

/// The body a general fuse built, beside the identities it created.
#[derive(Debug, Clone, PartialEq)]
pub struct FuseResult {
    pub body: Body,
    pub journal: TopologyJournal,
}

/// Options controlling simplification and post-split cleanup in [`general_fuse_with_options`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FuseOptions {
    /// Merge adjacent co-surface faces after boolean cell assembly.
    pub simplify_faces: bool,
    /// Simplify merged curves (such as split circular rim chains) after merging.
    pub simplify_merged_curves: bool,
    /// Disable volumic face simplification even when `simplify_faces` is true.
    pub no_volumic_simplif: bool,
    /// Collapse edges shorter than this threshold after splitting; defaults to `tolerance.resolution`.
    pub micro_edge_tol: Option<f64>,
    /// Optional pre-boolean fuzzy alignment tolerance; when `Some(ft)` with `ft > tolerance.linear`,
    /// nearby vertices, nearly-coplanar/coaxial faces, and micro-slivers within `ft` are aligned.
    pub fuzzy_tolerance: Option<f64>,
}

impl Default for FuseOptions {
    fn default() -> Self {
        Self {
            simplify_faces: true,
            simplify_merged_curves: true,
            no_volumic_simplif: false,
            micro_edge_tol: None,
            fuzzy_tolerance: None,
        }
    }
}

/// The unified boolean: the cell decomposition of two bodies under `operation`.
pub fn general_fuse(
    a: &Body,
    b: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<FuseResult, KernelError> {
    general_fuse_with_options(a, b, operation, FuseOptions::default(), tolerance)
}

/// The unified boolean with explicit simplification and cleanup [`FuseOptions`].
pub fn general_fuse_with_options(
    a: &Body,
    b: &Body,
    operation: BooleanOperation,
    options: FuseOptions,
    tolerance: Tolerance,
) -> Result<FuseResult, KernelError> {
    let refuse = |reason: String| KernelError::unsupported(Capability::Boolean(operation), reason);
    if !(tolerance.linear.is_finite()
        && tolerance.linear > 0.0
        && tolerance.angular.is_finite()
        && tolerance.angular > 0.0)
    {
        return Err(refuse(
            "the tolerance is not a positive finite distance".to_owned(),
        ));
    }
    match (a.kind, b.kind) {
        (BodyKind::Solid, BodyKind::Solid) => {}
        (BodyKind::Solid, BodyKind::Sheet) => {
            let (keep_front, keep_back) = sheet_split_sides(operation);
            return split_solid_by_sheet_with_options(
                a, b, keep_front, keep_back, options, tolerance,
            );
        }
        (BodyKind::Sheet, BodyKind::Solid) => {
            let (keep_front, keep_back) = sheet_split_sides(operation);
            return split_solid_by_sheet_with_options(
                b, a, keep_front, keep_back, options, tolerance,
            );
        }
        _ => {
            return Err(refuse(format!(
                "the general fuse requires two solids or a solid and a sheet, got {} and {}",
                body_kind_name(a.kind),
                body_kind_name(b.kind),
            )));
        }
    }
    for body in [a, b] {
        if body.shells.iter().all(|shell| shell.faces.is_empty()) {
            return Err(refuse("a solid with no face bounds nothing".to_owned()));
        }
    }

    if operation == BooleanOperation::Intersection
        && let Some(result) = bicylinder_lenses(a, b, tolerance)
    {
        return Ok(result);
    }
    let (aligned_a, aligned_b, effective_options) = if let Some(ft) = options
        .fuzzy_tolerance
        .filter(|ft| ft.is_finite() && *ft > tolerance.linear)
    {
        let mut left = a.clone();
        let mut right = b.clone();
        fuzzy_align_bodies(&mut left, &mut right, ft, tolerance);
        let mut eff = options;
        eff.micro_edge_tol = Some(
            options
                .micro_edge_tol
                .unwrap_or(tolerance.resolution)
                .max(ft),
        );
        (Some(left), Some(right), eff)
    } else {
        (None, None, options)
    };
    let (prepared_a, prepared_b) = prepare_pair(
        aligned_a.as_ref().unwrap_or(a),
        aligned_b.as_ref().unwrap_or(b),
        tolerance,
    )?;
    let faces_a = prepared_a.faces.clone();
    let faces_b = prepared_b.faces.clone();

    let bounds_a = face_bounds(&prepared_a.body, &faces_a, tolerance)?;
    let bounds_b = face_bounds(&prepared_b.body, &faces_b, tolerance)?;
    let pairs = overlapping_pairs(&bounds_a, &bounds_b);

    // shortcut: a crossing clipped to *one piece* of a periodic surface states the piece, and the
    // restated circle is that piece's arc. Two faces on either side of one rim state the same branch
    // and therefore the same arc; a body whose rim is stated twice with different arcs (the marcher
    // clipping the same circle differently for two pairs of a seam-patched chart) is not welded
    // here — `ssi` would have to state the branch once. Upgrade when the marcher clips per branch.
    let mut cuts_a: Vec<Vec<SplitCurve>> = vec![Vec::new(); faces_a.len()];
    let mut cuts_b: Vec<Vec<SplitCurve>> = vec![Vec::new(); faces_b.len()];
    let mut coincident_a: BTreeMap<usize, Vec<(usize, bool)>> = BTreeMap::new();
    let mut coincident_b: BTreeMap<usize, Vec<(usize, bool)>> = BTreeMap::new();
    for (index_a, index_b) in pairs {
        let face_a = prepared_a
            .body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .find(|face| face.id == faces_a[index_a]);
        let face_b = prepared_b
            .body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .find(|face| face.id == faces_b[index_b]);
        let (Some(face_a), Some(face_b)) = (face_a, face_b) else {
            continue;
        };
        let (Some(surface_a), Some(surface_b)) = (
            prepared_a.body.surface(face_a.surface),
            prepared_b.body.surface(face_b.surface),
        ) else {
            continue;
        };
        let (Some(domain_a), Some(domain_b)) = (
            face_domain(&prepared_a.body, face_a, tolerance),
            face_domain(&prepared_b.body, face_b, tolerance),
        ) else {
            continue;
        };
        let outcome = match intersect_surfaces(surface_a, domain_a, surface_b, domain_b, tolerance)
        {
            Ok(outcome) => outcome,
            Err(_) => continue,
        };
        let coincident_sense = match &outcome {
            SsiOutcome::Coincident { same_sense } => Some(*same_sense),
            SsiOutcome::Disjoint => flat_nurbs_coincident(
                surface_a,
                face_a.domain,
                surface_b,
                face_b.domain,
                tolerance,
            ),
            _ => None,
        };
        if let Some(same_sense) = coincident_sense {
            let effective_same_sense = same_sense ^ (face_a.sense != face_b.sense);
            // Two coplanar faces meet over **part** of each as often as over all of it, and
            // only the other face's own rim says where that part ends. Each face is therefore
            // imprinted with the other's rim: the overlapping sub-face becomes a cell of its
            // own, and the rims around it are the neighbours' own split edges. A rim that runs
            // along the face's own boundary cuts nothing, which is the whole-face case.
            for cut in rims_into(
                &prepared_a.body,
                face_a,
                &prepared_b.body,
                face_b,
                tolerance,
            ) {
                push_unique_cut(&mut cuts_a[index_a], cut, tolerance);
            }
            for cut in rims_into(
                &prepared_b.body,
                face_b,
                &prepared_a.body,
                face_a,
                tolerance,
            ) {
                push_unique_cut(&mut cuts_b[index_b], cut, tolerance);
            }
            if patches_really_overlap(
                &prepared_a.body,
                face_a,
                &prepared_b.body,
                face_b,
                tolerance,
            ) {
                coincident_a
                    .entry(index_a)
                    .or_default()
                    .push((index_b, effective_same_sense));
                coincident_b
                    .entry(index_b)
                    .or_default()
                    .push((index_a, effective_same_sense));
            }
            continue;
        }
        match outcome {
            SsiOutcome::Coincident { .. } => {}
            SsiOutcome::Transverse { branches } => {
                let coaxial_circle = |branch: &crate::ssi::SsiBranch| -> Option<CurveDef> {
                    let ((sc, sr), (co, ca, cr)) = match (surface_a, surface_b) {
                        (
                            SurfaceDef::Sphere { centre, radius },
                            SurfaceDef::Cylinder {
                                origin,
                                axis,
                                radius: cr,
                            },
                        )
                        | (
                            SurfaceDef::Cylinder {
                                origin,
                                axis,
                                radius: cr,
                            },
                            SurfaceDef::Sphere { centre, radius },
                        ) => ((*centre, *radius), (*origin, *axis, *cr)),
                        _ => return None,
                    };
                    let axis = ca.normalized()?;
                    let offset = Vector3::from(sc) - Vector3::from(co);
                    let radial = offset - axis * offset.dot(axis);
                    if radial.length() > tolerance.linear || sr <= cr + tolerance.linear {
                        return None;
                    }
                    let dz = (sr * sr - cr * cr).sqrt();
                    let mid = branch.curve_3d.point_at(0.5);
                    let mid_z = (Vector3::from(mid) - Vector3::from(sc)).dot(axis);
                    let z = if mid_z >= 0.0 { dz } else { -dz };
                    Some(CurveDef::Circle {
                        centre: sc + axis * z,
                        normal: axis,
                        radius: cr,
                        start: 0.0,
                        span: std::f64::consts::TAU,
                    })
                };
                for branch in &branches {
                    let mut cut_a = SplitCurve::from_ssi_a(branch);
                    let mut cut_b = SplitCurve::from_ssi_b(branch);
                    if let Some(exact_circle) = coaxial_circle(branch) {
                        if let Some(pc_a) = sampled_pcurve(surface_a, &exact_circle, tolerance) {
                            cut_a = SplitCurve::new(exact_circle.clone(), pc_a, true);
                        }
                        if let Some(pc_b) = sampled_pcurve(surface_b, &exact_circle, tolerance) {
                            cut_b = SplitCurve::new(exact_circle, pc_b, true);
                        }
                    }
                    push_unique_cut(&mut cuts_a[index_a], cut_a, tolerance);
                    push_unique_cut(&mut cuts_b[index_b], cut_b, tolerance);
                }
            }
            SsiOutcome::Disjoint
            | SsiOutcome::TangentPoint { .. }
            | SsiOutcome::TangentLine { .. } => {}
        }
    }

    let mut sheets: Vec<Body> = Vec::new();
    let work_a = split_side(
        Side::Left,
        &prepared_a.body,
        &faces_a,
        &cuts_a,
        &mut sheets,
        operation,
        tolerance,
    )?;
    let work_b = split_side(
        Side::Right,
        &prepared_b.body,
        &faces_b,
        &cuts_b,
        &mut sheets,
        operation,
        tolerance,
    )?;

    let mut kept: Vec<CellData> = Vec::new();
    for side in [Side::Left, Side::Right] {
        let work = if side == Side::Left { &work_a } else { &work_b };
        let other = if side == Side::Left {
            &prepared_b.body
        } else {
            &prepared_a.body
        };
        let coincident = if side == Side::Left {
            &coincident_a
        } else {
            &coincident_b
        };
        let other_faces = if side == Side::Left {
            &faces_b
        } else {
            &faces_a
        };
        for item in work {
            let body = match item.sheet {
                Some(index) => &sheets[index],
                None => {
                    if side == Side::Left {
                        &prepared_a.body
                    } else {
                        &prepared_b.body
                    }
                }
            };
            let Some(face) = body
                .shells
                .iter()
                .flat_map(|shell| &shell.faces)
                .find(|face| face.id == item.face)
            else {
                continue;
            };
            let point = match item
                .probe
                .or_else(|| sample_interior_point(body, face, tolerance).map(|(point, _)| point))
            {
                Some(point) => point,
                None => {
                    let Some(surface) = body.surface(face.surface) else {
                        continue;
                    };
                    let (u0, u1, v0, v1) = match face.domain {
                        Some(domain) => (domain.u0, domain.u1, domain.v0, domain.v1),
                        None => (0.0, 1.0, 0.0, 1.0),
                    };
                    surface.eval((u0 + u1) * 0.5, (v0 + v1) * 0.5).point
                }
            };
            let mut location = classify_point(other, point, tolerance)?;
            let mut stated = if matches!(location, PointLocation::OnBoundary { .. }) {
                coincident_sense_at_subface(
                    other,
                    other_faces,
                    coincident.get(&item.origin).map(Vec::as_slice),
                    body,
                    face,
                    point,
                    tolerance,
                )
            } else {
                None
            };
            if stated.is_none()
                && let PointLocation::OnBoundary {
                    face: partner_id, ..
                } = location
                && let Some((refined_loc, refined_stated)) =
                    refine_tangent_boundary_cell(body, face, other, partner_id, point, tolerance)
            {
                location = refined_loc;
                stated = refined_stated;
            }
            let kept_it = survives(operation, side, stated, location);
            if !kept_it {
                continue;
            }
            let origin_id = if side == Side::Left {
                faces_a[item.origin]
            } else {
                faces_b[item.origin]
            };
            let mut cell = cell_of(side, origin_id, body, face, Some(point));
            if side == Side::Right && operation == BooleanOperation::Removal {
                cell.sense = cell.sense.flipped();
                for loop_ in &mut cell.loops {
                    loop_.coedges.reverse();
                    for coedge in &mut loop_.coedges {
                        coedge.sense = coedge.sense.flipped();
                    }
                }
            }
            kept.push(cell);
        }
    }
    if kept.is_empty() {
        return Err(refuse(format!(
            "the {operation:?} leaves no boundary: the two solids do not meet in the way asked for"
        )));
    }
    let kept = merge_cells(kept, tolerance);
    let kept = if operation == BooleanOperation::Intersection {
        kept
    } else {
        split_far_caps(kept, tolerance)
    };
    let kept = upright_frames(kept);
    let next_id = max_entity_id(a).max(max_entity_id(b)) + 1;
    let built = assemble_cells(
        &kept,
        &faces_a,
        &faces_b,
        next_id,
        effective_options,
        tolerance,
    )?;
    crate::validate::validate(&built.body).map_err(|error| {
        refuse(format!(
            "the assembled cell is not a valid solid: {}",
            error.check()
        ))
    })?;
    Ok(built)
}

fn body_kind_name(kind: BodyKind) -> &'static str {
    match kind {
        BodyKind::Solid => "solid",
        BodyKind::Sheet => "sheet",
        BodyKind::Wire => "wire",
        BodyKind::NonManifold => "non-manifold",
    }
}

fn sheet_split_sides(operation: BooleanOperation) -> (bool, bool) {
    match operation {
        BooleanOperation::Intersection => (true, false),
        BooleanOperation::Union | BooleanOperation::Removal => (true, true),
    }
}

/// Classify a post-split sub-face against candidate coincident partner faces using an interior
/// sample point projected onto each partner face's UV trim.
fn coincident_sense_at_subface(
    other: &Body,
    other_faces: &[EntityId],
    candidates: Option<&[(usize, bool)]>,
    subface_body: &Body,
    subface: &Face,
    fallback_point: Point3,
    tolerance: Tolerance,
) -> Option<bool> {
    let candidates = candidates?;
    let probe = sample_interior_point(subface_body, subface, tolerance)
        .map(|(pt, _)| pt)
        .unwrap_or(fallback_point);
    let max_dist = (tolerance.linear * 100.0).max(1e-9);
    for &(partner_index, same_sense) in candidates {
        let Some(&partner_id) = other_faces.get(partner_index) else {
            continue;
        };
        let Some(partner_face) = other
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .find(|face| face.id == partner_id)
        else {
            continue;
        };
        let Some(partner_surface) = other.surface(partner_face.surface) else {
            continue;
        };
        if let Some(projection) =
            partner_surface.closest_point(probe, partner_face.domain, tolerance.linear.max(1e-9))
            && projection.distance <= max_dist
            && crate::classify::point_in_face_uv(
                other,
                partner_face,
                (projection.u, projection.v),
                tolerance,
            )
        {
            return Some(same_sense);
        }
    }
    None
}

/// Split a `Solid` by a `Sheet` along their surface intersections, keeping the requested side(s).
///
/// Front is the half-space in the direction of the sheet's face normals; back is the opposite
/// half-space. When both `keep_front` and `keep_back` are true, the returned body contains two
/// closed shells.
pub fn split_solid_by_sheet(
    solid: &Body,
    sheet: &Body,
    keep_front: bool,
    keep_back: bool,
    tolerance: Tolerance,
) -> Result<FuseResult, KernelError> {
    split_solid_by_sheet_with_options(
        solid,
        sheet,
        keep_front,
        keep_back,
        FuseOptions::default(),
        tolerance,
    )
}

fn split_solid_by_sheet_with_options(
    solid: &Body,
    sheet: &Body,
    keep_front: bool,
    keep_back: bool,
    options: FuseOptions,
    tolerance: Tolerance,
) -> Result<FuseResult, KernelError> {
    let refuse = |reason: String| {
        KernelError::unsupported(Capability::Boolean(BooleanOperation::Removal), reason)
    };
    if solid.kind != BodyKind::Solid {
        return Err(refuse(format!(
            "split_solid_by_sheet requires a solid first operand, got {}",
            body_kind_name(solid.kind)
        )));
    }
    if sheet.kind != BodyKind::Sheet {
        return Err(refuse(format!(
            "split_solid_by_sheet requires a sheet second operand, got {}",
            body_kind_name(sheet.kind)
        )));
    }
    if solid.shells.iter().all(|shell| shell.faces.is_empty())
        || sheet.shells.iter().all(|shell| shell.faces.is_empty())
    {
        return Err(refuse(
            "both solid and sheet must have at least one face".to_owned(),
        ));
    }
    if !(keep_front || keep_back) {
        return Err(refuse(
            "split_solid_by_sheet requires at least one of keep_front or keep_back".to_owned(),
        ));
    }
    if !(tolerance.linear.is_finite()
        && tolerance.linear > 0.0
        && tolerance.angular.is_finite()
        && tolerance.angular > 0.0)
    {
        return Err(refuse(
            "the tolerance is not a positive finite distance".to_owned(),
        ));
    }

    let (prepared_solid, prepared_sheet) = prepare_pair(solid, sheet, tolerance)?;
    let faces_solid = prepared_solid.faces.clone();
    let faces_sheet = prepared_sheet.faces.clone();
    let bounds_solid = face_bounds(&prepared_solid.body, &faces_solid, tolerance)?;
    let bounds_sheet = face_bounds(&prepared_sheet.body, &faces_sheet, tolerance)?;
    let pairs = overlapping_pairs(&bounds_solid, &bounds_sheet);

    let mut cuts_solid: Vec<Vec<SplitCurve>> = vec![Vec::new(); faces_solid.len()];
    let mut cuts_sheet: Vec<Vec<SplitCurve>> = vec![Vec::new(); faces_sheet.len()];
    for (index_solid, index_sheet) in pairs {
        let face_solid = prepared_solid
            .body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .find(|face| face.id == faces_solid[index_solid]);
        let face_sheet = prepared_sheet
            .body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .find(|face| face.id == faces_sheet[index_sheet]);
        let (Some(face_solid), Some(face_sheet)) = (face_solid, face_sheet) else {
            continue;
        };
        let (Some(surface_solid), Some(surface_sheet)) = (
            prepared_solid.body.surface(face_solid.surface),
            prepared_sheet.body.surface(face_sheet.surface),
        ) else {
            continue;
        };
        let (Some(domain_solid), Some(domain_sheet)) = (
            face_domain(&prepared_solid.body, face_solid, tolerance),
            face_domain(&prepared_sheet.body, face_sheet, tolerance),
        ) else {
            continue;
        };
        let Ok(outcome) = intersect_surfaces(
            surface_solid,
            domain_solid,
            surface_sheet,
            domain_sheet,
            tolerance,
        ) else {
            continue;
        };
        match outcome {
            SsiOutcome::Transverse { branches } => {
                for branch in &branches {
                    push_unique_cut(
                        &mut cuts_solid[index_solid],
                        SplitCurve::from_ssi_a(branch),
                        tolerance,
                    );
                    push_unique_cut(
                        &mut cuts_sheet[index_sheet],
                        SplitCurve::from_ssi_b(branch),
                        tolerance,
                    );
                }
            }
            SsiOutcome::Coincident { .. } => {
                for cut in rims_into(
                    &prepared_solid.body,
                    face_solid,
                    &prepared_sheet.body,
                    face_sheet,
                    tolerance,
                ) {
                    push_unique_cut(&mut cuts_solid[index_solid], cut, tolerance);
                }
                for cut in rims_into(
                    &prepared_sheet.body,
                    face_sheet,
                    &prepared_solid.body,
                    face_solid,
                    tolerance,
                ) {
                    push_unique_cut(&mut cuts_sheet[index_sheet], cut, tolerance);
                }
            }
            SsiOutcome::Disjoint
            | SsiOutcome::TangentPoint { .. }
            | SsiOutcome::TangentLine { .. } => {}
        }
    }

    let mut sheets: Vec<Body> = Vec::new();
    let work_solid = split_side(
        Side::Left,
        &prepared_solid.body,
        &faces_solid,
        &cuts_solid,
        &mut sheets,
        BooleanOperation::Removal,
        tolerance,
    )?;
    let work_sheet = split_side(
        Side::Right,
        &prepared_sheet.body,
        &faces_sheet,
        &cuts_sheet,
        &mut sheets,
        BooleanOperation::Removal,
        tolerance,
    )?;

    let mut kept_sheet_cells: Vec<CellData> = Vec::new();
    for item in work_sheet {
        let body = match item.sheet {
            Some(index) => &sheets[index],
            None => &prepared_sheet.body,
        };
        let Some(face) = body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .find(|face| face.id == item.face)
        else {
            continue;
        };
        let Some(point) = item
            .probe
            .or_else(|| sample_interior_point(body, face, tolerance).map(|(p, _)| p))
        else {
            continue;
        };
        if matches!(
            classify_point(&prepared_solid.body, point, tolerance)?,
            PointLocation::Inside
        ) {
            kept_sheet_cells.push(cell_of(
                Side::Right,
                faces_sheet[item.origin],
                body,
                face,
                Some(point),
            ));
        }
    }
    if kept_sheet_cells.is_empty() {
        return Err(refuse(
            "the sheet does not pass through the interior of the solid".to_owned(),
        ));
    }

    let mut front_solid_cells: Vec<CellData> = Vec::new();
    let mut back_solid_cells: Vec<CellData> = Vec::new();
    for item in work_solid {
        let body = match item.sheet {
            Some(index) => &sheets[index],
            None => &prepared_solid.body,
        };
        let Some(face) = body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .find(|face| face.id == item.face)
        else {
            continue;
        };
        let Some(point) = item
            .probe
            .or_else(|| sample_interior_point(body, face, tolerance).map(|(p, _)| p))
        else {
            continue;
        };
        let Some(is_front) = classify_side_of_sheet(&prepared_sheet.body, point, tolerance) else {
            continue;
        };
        let cell = cell_of(
            Side::Left,
            faces_solid[item.origin],
            body,
            face,
            Some(point),
        );
        if is_front {
            front_solid_cells.push(cell);
        } else {
            back_solid_cells.push(cell);
        }
    }

    let next_id = max_entity_id(solid).max(max_entity_id(sheet)) + 1;
    let build_half =
        |solid_cells: Vec<CellData>, flip_cap: bool| -> Result<FuseResult, KernelError> {
            let mut cells = solid_cells;
            for cap in &kept_sheet_cells {
                let mut cap = cap.clone();
                if flip_cap {
                    cap.sense = cap.sense.flipped();
                    for loop_ in &mut cap.loops {
                        loop_.coedges.reverse();
                        for coedge in &mut loop_.coedges {
                            coedge.sense = coedge.sense.flipped();
                        }
                    }
                }
                cells.push(cap);
            }
            let cells = split_far_caps(merge_cells(cells, tolerance), tolerance);
            let cells = upright_frames(cells);
            let built = assemble_cells(
                &cells,
                &faces_solid,
                &faces_sheet,
                next_id,
                options,
                tolerance,
            )?;
            crate::validate::validate(&built.body).map_err(|error| {
                refuse(format!(
                    "the split solid half is not a valid solid: {}",
                    error.check()
                ))
            })?;
            Ok(built)
        };

    match (keep_front, keep_back) {
        (true, false) => build_half(front_solid_cells, true),
        (false, true) => build_half(back_solid_cells, false),
        (true, true) => {
            let front = build_half(front_solid_cells, true)?;
            let back = build_half(back_solid_cells, false)?;
            let combined = combine_disjoint_solids(&front.body, &back.body, tolerance);
            crate::validate::validate(&combined).map_err(|error| {
                refuse(format!(
                    "the split solid is not a valid solid: {}",
                    error.check()
                ))
            })?;
            Ok(FuseResult {
                body: combined,
                journal: front.journal,
            })
        }
        (false, false) => unreachable!(),
    }
}

fn classify_side_of_sheet(sheet: &Body, point: Point3, tolerance: Tolerance) -> Option<bool> {
    let mut best_inside: Option<(f64, f64)> = None;
    let mut best_any: Option<(f64, f64)> = None;
    for face in sheet.shells.iter().flat_map(|shell| &shell.faces) {
        let Some(surface) = sheet.surface(face.surface) else {
            continue;
        };
        let Some(proj) = surface.closest_point(point, face.domain, tolerance.linear.max(1e-9))
        else {
            continue;
        };
        let mut normal = surface.eval(proj.u, proj.v).normal;
        if face.sense == Sense::Reversed {
            normal = normal * -1.0;
        }
        let dot = (Vector3::from(point) - Vector3::from(proj.point)).dot(normal);
        if crate::classify::point_in_face_uv(sheet, face, (proj.u, proj.v), tolerance) {
            if best_inside.is_none_or(|(d, _)| proj.distance < d) {
                best_inside = Some((proj.distance, dot));
            }
        } else if best_any.is_none_or(|(d, _)| proj.distance < d) {
            best_any = Some((proj.distance, dot));
        }
    }
    best_inside.or(best_any).map(|(_, dot)| dot >= 0.0)
}

fn combine_disjoint_solids(first: &Body, second: &Body, tolerance: Tolerance) -> Body {
    let highest = first
        .vertices
        .iter()
        .map(|v| v.id.value())
        .chain(first.edges.iter().map(|e| e.id.value()))
        .chain(
            first
                .shells
                .iter()
                .flat_map(|s| s.faces.iter())
                .map(|f| f.id.value()),
        )
        .chain(std::iter::once(first.id.value()))
        .max()
        .unwrap_or(0);
    let mut builder = Builder::starting_at(highest + 1);
    let mut surfaces = first.surfaces.clone();
    let mut curves = first.curves.clone();
    let mut vertices = first.vertices.clone();
    let mut edges = first.edges.clone();
    let mut shells = first.shells.clone();

    let surface_offset = surfaces.len();
    surfaces.extend(second.surfaces.iter().cloned());
    let curve_offset = curves.len();
    curves.extend(second.curves.iter().cloned());

    let mut vertex_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for v in &second.vertices {
        let new_id = builder.id();
        vertex_map.insert(v.id, new_id);
        vertices.push(Vertex {
            id: new_id,
            point: v.point,
            tolerance: v.tolerance,
        });
    }
    let mut edge_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for e in &second.edges {
        let new_id = builder.id();
        edge_map.insert(e.id, new_id);
        edges.push(Edge {
            id: new_id,
            curve: CurveRef(e.curve.0 + curve_offset),
            vertices: [vertex_map[&e.vertices[0]], vertex_map[&e.vertices[1]]],
            tolerance: e.tolerance,
        });
    }
    for shell in &second.shells {
        let mut faces = Vec::with_capacity(shell.faces.len());
        for f in &shell.faces {
            let loops = f
                .loops
                .iter()
                .map(|l| Loop {
                    internal: l.internal,
                    split: l.split,
                    coedges: l
                        .coedges
                        .iter()
                        .map(|c| Coedge {
                            edge: edge_map[&c.edge],
                            sense: c.sense,
                            pcurve: c.pcurve.clone(),
                        })
                        .collect(),
                })
                .collect();
            faces.push(Face {
                id: builder.id(),
                surface: SurfaceRef(f.surface.0 + surface_offset),
                sense: f.sense,
                loops,
                domain: f.domain,
                tolerance: f.tolerance,
            });
        }
        shells.push(Shell { faces });
    }
    vertices.sort_by_key(|v| v.id.value());
    edges.sort_by_key(|e| e.id.value());
    let mut combined = Body {
        kind: BodyKind::Solid,
        id: builder.id(),
        tolerance,
        sweep: None,
        shells,
        edges,
        vertices,
        surfaces,
        curves,
    };
    normalize_tolerances(&mut combined);
    combined
}

/// Two perpendicular cylinders, stated as the four lens faces of their crossing.
///
/// A perpendicular pair is decided by its two radii: the band on the smaller cylinder between its
/// two crossing curves, and the two lens patches it cuts from the larger one. Each boundary arc is
/// the analytic point of both surfaces, fitted once and shared by the faces on either side.
///
/// Each lobe is a `SurfaceDef::Cylinder` face whose outer loop is the two intersection arcs; the
/// loop's `split` marks where the second rim starts, which is the shape the cylinder mesher and the
/// mass term read.
fn bicylinder_lenses(a: &Body, b: &Body, tolerance: Tolerance) -> Option<FuseResult> {
    const SEGMENTS: usize = 32;
    let (origin, ex, ey, ez, radius_one, radius_two, equal) = perpendicular_frame(a, b, tolerance)?;
    if radius_one > radius_two {
        return bicylinder_lenses(b, a, tolerance);
    }
    let radius = radius_one;
    let lens_radius = radius_two;
    let height = (lens_radius * lens_radius - radius * radius)
        .max(0.0)
        .sqrt();
    let mut builder = Builder::new().journalled();
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut vertex = |point: Point3, builder: &mut Builder| {
        let id = builder.id();
        vertices.push(Vertex {
            id,
            point,
            tolerance,
        });
        id
    };
    let mut edge = |curve: CurveDef, pair: [EntityId; 2], builder: &mut Builder| {
        curves.push(curve);
        let index = curves.len() - 1;
        let id = builder.id();
        edges.push(Edge {
            id,
            curve: CurveRef(index),
            vertices: pair,
            tolerance,
        });
        id
    };
    let half = std::f64::consts::FRAC_PI_2;
    let height_at = |theta: f64| {
        (lens_radius * lens_radius - radius * radius * theta.sin() * theta.sin())
            .max(0.0)
            .sqrt()
    };
    let point = |sign: f64, side: f64, k: usize| {
        let start = if sign > 0.0 { -half } else { half };
        let theta = start + (std::f64::consts::PI / SEGMENTS as f64) * k as f64;
        let radial = ex * (radius * theta.cos()) + ey * (radius * theta.sin());
        origin + radial + ez * (side * height_at(theta))
    };
    let plus = vertex(origin + ey * radius + ez * height, &mut builder);
    let minus = vertex(origin + ey * -radius + ez * height, &mut builder);
    let (down_plus, down_minus) = if equal {
        (plus, minus)
    } else {
        (
            vertex(origin + ey * radius + ez * -height, &mut builder),
            vertex(origin + ey * -radius + ez * -height, &mut builder),
        )
    };
    let mut build = |sign: f64, side: f64| -> Option<(Vec<EntityId>, Vec<EntityId>)> {
        let (start_end, finish_end) = if side >= 0.0 {
            (minus, plus)
        } else {
            (down_minus, down_plus)
        };
        let mut nodes = Vec::with_capacity(SEGMENTS + 1);
        for k in 0..=SEGMENTS {
            let id = if k == 0 {
                if sign > 0.0 { start_end } else { finish_end }
            } else if k == SEGMENTS {
                if sign > 0.0 { finish_end } else { start_end }
            } else {
                vertex(point(sign, side, k), &mut builder)
            };
            nodes.push(id);
        }
        let mut arcs = Vec::with_capacity(SEGMENTS);
        for k in 0..SEGMENTS {
            let one = point(sign, side, k);
            let two = point(sign, side, k + 1);
            let middle = point(sign, side, k);
            let _ = middle;
            let fitted = crate::nurbs_ops::fit_cubic_curve(
                |t| {
                    let theta = if sign > 0.0 { -half } else { half }
                        + (std::f64::consts::PI / SEGMENTS as f64) * (k as f64 + t);
                    let radial = ex * (radius * theta.cos()) + ey * (radius * theta.sin());
                    origin + radial + ez * (side * height_at(theta))
                },
                (tolerance.linear * 1e-2).max(1e-10),
                32,
            )
            .ok()?;
            let _ = (one, two);
            arcs.push(edge(
                CurveDef::Nurbs(fitted),
                [nodes[k], nodes[k + 1]],
                &mut builder,
            ));
        }
        Some((nodes, arcs))
    };
    let (_, top_plus) = build(1.0, 1.0)?;
    let (_, top_minus) = build(-1.0, 1.0)?;
    let (_, low_plus) = build(1.0, -1.0)?;
    let (_, low_minus) = build(-1.0, -1.0)?;
    let surface_one = SurfaceDef::Cylinder {
        origin,
        axis: ez,
        radius,
    };
    let surface_two = SurfaceDef::Cylinder {
        origin,
        axis: ex,
        radius: lens_radius,
    };
    let pcurve = |surface: &SurfaceDef, curve: &CurveDef| -> Option<PCurve> {
        let mut control: Vec<Point2> = Vec::new();
        let mut previous: Option<f64> = None;
        const STEPS: usize = 8;
        for step in 0..=STEPS {
            let point = curve.point_at(step as f64 / STEPS as f64);
            let (mut u, v) = crate::pcurve::parameters(surface, point)
                .or_else(|| surface.invert(point, None, (tolerance.linear * 0.01).max(1e-12)))?;
            if let Some(last) = previous {
                while u - last > std::f64::consts::PI {
                    u -= std::f64::consts::TAU;
                }
                while last - u > std::f64::consts::PI {
                    u += std::f64::consts::TAU;
                }
            }
            previous = Some(u);
            control.push(Point2::new(u, v));
        }
        let mut knots = vec![0.0, 0.0];
        for step in 1..STEPS {
            knots.push(step as f64 / STEPS as f64);
        }
        knots.extend([1.0, 1.0]);
        cadio_model::NurbsCurve2::new(1, control, vec![1.0; STEPS + 1], knots)
            .ok()
            .map(PCurve::Nurbs2)
    };
    let surfaces = vec![surface_one, surface_two];
    let face_of = |surface: usize,
                   forward: &[EntityId],
                   second: &[EntityId],
                   reversed_second: bool,
                   builder: &mut Builder,
                   faces: &mut Vec<Face>| {
        let id = builder.id();
        let stated = &surfaces[surface];
        let mut coedges = Vec::with_capacity(forward.len() + second.len());
        for edge in forward {
            let record = edges
                .iter()
                .find(|record| record.id == *edge)
                .expect("edge");
            let curve = curves[record.curve.0].clone();
            coedges.push(Coedge {
                pcurve: pcurve(stated, &curve),
                edge: *edge,
                sense: Sense::Forward,
            });
        }
        let order: Vec<EntityId> = if reversed_second {
            second.iter().rev().copied().collect()
        } else {
            second.to_vec()
        };
        for edge in order {
            let record = edges.iter().find(|record| record.id == edge).expect("edge");
            let curve = curves[record.curve.0].clone();
            coedges.push(Coedge {
                pcurve: pcurve(stated, &curve),
                edge,
                sense: if reversed_second {
                    Sense::Reversed
                } else {
                    Sense::Forward
                },
            });
        }
        faces.push(Face {
            id,
            surface: SurfaceRef(surface),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                coedges,
                split: Some(forward.len()),
            }],
            domain: None,
            tolerance,
        });
    };
    let mut faces: Vec<Face> = Vec::new();
    if equal {
        face_of(0, &low_plus, &top_plus, true, &mut builder, &mut faces);
        face_of(0, &low_minus, &top_minus, true, &mut builder, &mut faces);
        face_of(1, &top_minus, &top_plus, false, &mut builder, &mut faces);
        face_of(1, &low_minus, &low_plus, false, &mut builder, &mut faces);
    } else {
        // The smaller wall is one band between its two closed crossing loops: the shape the
        // cylinder strip mesher reads directly against the shared crossing arcs.
        let id = builder.id();
        let stated = &surfaces[0];
        let mut top_loop = Vec::new();
        for edge in top_plus.iter().chain(top_minus.iter()) {
            let record = edges
                .iter()
                .find(|record| record.id == *edge)
                .expect("edge");
            let curve = curves[record.curve.0].clone();
            top_loop.push(Coedge {
                pcurve: pcurve(stated, &curve),
                edge: *edge,
                sense: Sense::Forward,
            });
        }
        let mut low_loop = Vec::new();
        for edge in low_plus.iter().chain(low_minus.iter()) {
            let record = edges
                .iter()
                .find(|record| record.id == *edge)
                .expect("edge");
            let curve = curves[record.curve.0].clone();
            low_loop.push(Coedge {
                pcurve: pcurve(stated, &curve),
                edge: *edge,
                sense: Sense::Forward,
            });
        }
        faces.push(Face {
            id,
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![
                Loop {
                    internal: false,
                    coedges: top_loop,
                    split: None,
                },
                Loop {
                    internal: false,
                    coedges: low_loop,
                    split: None,
                },
            ],
            domain: None,
            tolerance,
        });
        face_of(1, &top_minus, &top_plus, false, &mut builder, &mut faces);
        face_of(1, &low_minus, &low_plus, false, &mut builder, &mut faces);
    }
    vertices.sort_by_key(|vertex| vertex.id.value());
    edges.sort_by_key(|edge| edge.id.value());
    let mut body = Body {
        kind: BodyKind::Solid,
        id: builder.id(),
        tolerance,
        sweep: None,
        shells: vec![Shell { faces }],
        edges,
        vertices,
        surfaces,
        curves,
    };
    // The fitted arcs are graded to a hundredth of the body's tolerance; their corners are pinned
    // at that grade, which is looser than the face's own and keeps the ordering the validator asks.
    let corner = Tolerance {
        linear: tolerance.linear * 100.0,
        ..tolerance
    };
    for vertex in &mut body.vertices {
        vertex.tolerance = corner;
    }
    for edge in &mut body.edges {
        edge.tolerance = corner;
    }
    orient_loops(&mut body);
    for _ in 0..2 {
        let Ok(parts) = crate::tessellate::tessellate_faces(&body, tolerance) else {
            break;
        };
        let mut changed = false;
        for (id, triangles) in parts {
            let volume: f64 = triangles
                .iter()
                .map(|t| Vector3::from(t.a).dot(Vector3::from(t.b).cross(Vector3::from(t.c))) / 6.0)
                .sum();
            if volume < 0.0
                && let Some(face) = body
                    .shells
                    .iter_mut()
                    .flat_map(|shell| &mut shell.faces)
                    .find(|face| face.id == id)
            {
                face.sense = face.sense.flipped();
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    crate::pcurve::fill_pcurves(&mut body);
    if crate::validate::validate(&body).is_err() {
        return None;
    }
    Some(FuseResult {
        body,
        journal: builder.take_journal().unwrap_or_default(),
    })
}

#[allow(clippy::type_complexity)]
fn perpendicular_frame(
    a: &Body,
    b: &Body,
    tolerance: Tolerance,
) -> Option<(Point3, Vector3, Vector3, Vector3, f64, f64, bool)> {
    let one = a.surfaces.iter().find_map(|surface| match surface {
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => Some((*origin, axis.normalized()?, *radius)),
        _ => None,
    })?;
    let two = b.surfaces.iter().find_map(|surface| match surface {
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => Some((*origin, axis.normalized()?, *radius)),
        _ => None,
    })?;
    let (origin_one, axis_one, radius_one) = one;
    let (origin_two, axis_two, radius_two) = two;
    if axis_one.dot(axis_two).abs() > 1e-9 || radius_one <= 0.0 || radius_two <= 0.0 {
        return None;
    }
    let between = Vector3::from(origin_two) - Vector3::from(origin_one);
    let closest = origin_two + axis_two * -between.dot(axis_two);
    let offset = Vector3::from(closest) - Vector3::from(origin_one);
    let apart = offset - axis_one * offset.dot(axis_one);
    if apart.length() > (tolerance.linear * 100.0).max(1e-6) {
        return None;
    }
    let ex = axis_two;
    let ez = axis_one;
    let ey = ez.cross(ex).normalized()?;
    let equal = (radius_one - radius_two).abs() <= (tolerance.linear * 100.0).max(1e-9);
    Some((closest, ex, ey, ez, radius_one, radius_two, equal))
}

/// The two bodies with every rim this build can state, ready for splitting.
///
/// A face that states its whole parameter box and no loop is an untrimmed patch: its box is its
/// boundary. Such a face cannot be imprinted because it has no rim to cross, so the rim its own
/// surface names — the circle a periodic patch closes on — is stated once and shared by the faces
/// that meet along it. Everything else is left as it was.
fn prepare_pair(
    a: &Body,
    b: &Body,
    tolerance: Tolerance,
) -> Result<(Prepared, Prepared), KernelError> {
    let mut left = a.clone();
    let mut right = b.clone();
    for body in [&mut left, &mut right] {
        pcurve::fill_pcurves(body);
        close_untrimmed(body, tolerance)?;
        pcurve::fill_pcurves(body);
        subdivide_line_pcurves(body);
        stamp_domains(body, tolerance);
    }
    let prepared = |body: Body| {
        let faces = body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .map(|face| face.id)
            .collect();
        Prepared { body, faces }
    };
    Ok((prepared(left), prepared(right)))
}

/// State a straight pcurve as a sampled run rather than one chord.
///
/// A single chord in a periodic chart has no intermediate point, so a walk that closes a loop by
/// sounding each segment's start sees the seam at `0` and then at `0` again instead of at one whole
/// turn. A few points along the same line keep the run where it was stated while letting the chart
/// read its extent.
fn subdivide_line_pcurves(body: &mut Body) {
    for face in body.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
        for coedge in face.loops.iter_mut().flat_map(|loop_| &mut loop_.coedges) {
            let Some(PCurve::Line2 { from, to }) = &coedge.pcurve else {
                continue;
            };
            let (from, to) = (*from, *to);
            const STEPS: usize = 8;
            let control: Vec<Point2> = (0..=STEPS)
                .map(|step| {
                    let t = step as f64 / STEPS as f64;
                    Point2::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t)
                })
                .collect();
            let mut knots = vec![0.0, 0.0];
            for step in 1..STEPS {
                knots.push(step as f64 / STEPS as f64);
            }
            knots.extend([1.0, 1.0]);
            if let Ok(curve) =
                cadio_model::NurbsCurve2::new(1, control, vec![1.0; STEPS + 1], knots)
            {
                coedge.pcurve = Some(PCurve::Nurbs2(curve));
            }
        }
    }
}

/// State the parameter box of every face that does not: a chart that does not know how far its
/// surface reaches cannot answer where a point is, and a hemisphere's own winding states its half.
fn stamp_domains(body: &mut Body, tolerance: Tolerance) {
    let ids: Vec<EntityId> = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .filter(|face| face.domain.is_none())
        .map(|face| face.id)
        .collect();
    for id in ids {
        let Some(face) = body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .find(|face| face.id == id)
            .cloned()
        else {
            continue;
        };
        let Some(domain) = face_domain(body, &face, tolerance) else {
            continue;
        };
        if let Some(stored) = body
            .shells
            .iter_mut()
            .flat_map(|shell| &mut shell.faces)
            .find(|face| face.id == id)
        {
            stored.domain = Some(domain);
        }
    }
}

struct Prepared {
    body: Body,
    faces: Vec<EntityId>,
}

/// Give an untrimmed periodic patch the rim its own parameter box states.
fn close_untrimmed(body: &mut Body, tolerance: Tolerance) -> Result<(), KernelError> {
    let work: Vec<(usize, usize, Face)> = body
        .shells
        .iter()
        .enumerate()
        .flat_map(|(shell, shell_)| {
            shell_
                .faces
                .iter()
                .enumerate()
                .filter(|(_, face)| face.loops.iter().all(|loop_| loop_.coedges.is_empty()))
                .map(move |(face, face_)| (shell, face, face_.clone()))
        })
        .collect();
    if work.is_empty() {
        return Ok(());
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
    // The rims this pass already built: an edge is stated once and shared by the faces that use it.
    let mut rims: Vec<(EntityId, CurveDef)> = Vec::new();
    for (shell, face_index, face) in work {
        let Some(domain) = face.domain else {
            return Err(refuse_untrimmed(
                "a face with no loop and no stated parameter box",
            ));
        };
        let Some(surface) = body.surfaces.get(face.surface.0).cloned() else {
            return Err(refuse_untrimmed("a face that names no surface"));
        };
        let rim_curves = closing_rims(&surface, domain, face.sense, tolerance)?;
        if rim_curves.is_empty() {
            return Err(refuse_untrimmed(
                "a periodic patch whose box has no non-degenerate closing rim",
            ));
        }
        let mut loops = Vec::new();
        for (curve, pcurve) in rim_curves {
            let (edge, reused) = match rims
                .iter()
                .find(|(_, stated)| curve_direction(&curve, stated, tolerance).is_some())
            {
                Some((edge, stated)) => {
                    let same = curve_direction(&curve, stated, tolerance) == Some(true);
                    (*edge, Some((same, stated)))
                }
                None => {
                    let start = curve.point_at(0.0);
                    let vertex = builder.id();
                    body.vertices.push(Vertex {
                        id: vertex,
                        point: start,
                        tolerance,
                    });
                    let index = body.curves.len();
                    body.curves.push(curve.clone());
                    let edge = builder.id();
                    body.edges.push(Edge {
                        id: edge,
                        curve: CurveRef(index),
                        vertices: [vertex, vertex],
                        tolerance,
                    });
                    rims.push((edge, curve.clone()));
                    (edge, None)
                }
            };
            let (sense, pcurve) = match reused {
                Some((true, _)) => (Sense::Forward, pcurve),
                Some((false, _)) => (Sense::Reversed, pcurve_reversed(&pcurve)),
                None => (Sense::Forward, pcurve),
            };
            loops.push(Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: Some(pcurve),
                    edge,
                    sense,
                }],
            });
        }
        body.shells[shell].faces[face_index].loops = loops;
    }
    body.vertices.sort_by_key(|vertex| vertex.id.value());
    body.edges.sort_by_key(|edge| edge.id.value());
    Ok(())
}

fn refuse_untrimmed(reason: &'static str) -> KernelError {
    KernelError::unsupported(
        Capability::Boolean(BooleanOperation::Union),
        format!("an untrimmed patch needs its boundary stated: {reason}"),
    )
}

/// The surface's own closing period along `u`, or one its two ends agree on within tolerance.
///
/// A translated spline's first and last control rows can differ in the last bits while naming the
/// same circle, which the exact period test refuses. Sampling the two ends is the statement the
/// geometry actually makes.
fn surface_period_u(surface: &SurfaceDef, tolerance: Tolerance) -> Option<f64> {
    if let Some(period) = surface.period().0 {
        return Some(period);
    }
    let SurfaceDef::Nurbs(patch) = surface else {
        return None;
    };
    let ([u0, u1], [v0, v1]) = patch.domain();
    let admitted = (tolerance.linear * 100.0).max(1e-9);
    let closes = (0..=4).all(|step| {
        let v = v0 + (v1 - v0) * step as f64 / 4.0;
        surface
            .eval(u0, v)
            .point
            .distance(surface.eval(u1, v).point)
            <= admitted
    });
    closes.then_some(u1 - u0)
}

/// The rims a periodic parameter box states: the non-degenerate sides of its `v` range.
///
/// A hemisphere patch closes along `u` and opens from the equator to the pole, so its one rim is the
/// equator; a band has two. The 3D curve is stated in closed form when the side is a circle and
/// fitted otherwise, and its pcurve is the parameter line it was built from.
fn closing_rims(
    surface: &SurfaceDef,
    domain: Domain,
    _sense: Sense,
    tolerance: Tolerance,
) -> Result<Vec<(CurveDef, PCurve)>, KernelError> {
    let Some(period) = surface_period_u(surface, tolerance) else {
        return Err(refuse_untrimmed(
            "its parameter box is not periodic, so its rim is not one closing curve",
        ));
    };
    let u0 = domain.u0;
    let u1 = u0 + period.abs();
    let mut rims = Vec::new();
    for at_v in [domain.v0, domain.v1] {
        let samples: Vec<Point3> = (0..=16)
            .map(|step| {
                let u = u0 + (u1 - u0) * step as f64 / 16.0;
                surface.eval(u, at_v).point
            })
            .collect();
        let first = samples[0];
        let degenerate = samples
            .iter()
            .all(|point| point.distance(first) <= tolerance.linear * 10.0);
        if degenerate {
            continue;
        }
        let curve = rim_curve(surface, &samples, u0, u1, at_v, tolerance)?;
        // The direction the rim actually runs, read against the surface's own `u` tangent: the
        // pcurve must travel the same way the 3D curve does (ADR 0037).
        let tangent = curve.point_at(1e-4) - curve.point_at(0.0);
        let du = surface.eval(u0, at_v).du;
        let sign = if tangent.dot(du) >= 0.0 { 1.0 } else { -1.0 };
        let pcurve = PCurve::Line2 {
            from: Point2::new(u0, at_v),
            to: Point2::new(u0 + sign * (u1 - u0), at_v),
        };
        rims.push((curve, pcurve));
    }
    Ok(rims)
}

/// The 3D curve along a parameter side: a circle when the samples are one, a cubic fit otherwise.
fn rim_curve(
    surface: &SurfaceDef,
    samples: &[Point3],
    u0: f64,
    u1: f64,
    at_v: f64,
    tolerance: Tolerance,
) -> Result<CurveDef, KernelError> {
    fitted_line(
        &|t| surface.eval(u0 + (u1 - u0) * t, at_v).point,
        tolerance,
        samples,
    )
    .ok_or_else(|| refuse_untrimmed("a parameter side no fit could represent"))
}

/// The curve a parameter line states: a circle when its samples are one, a cubic fit otherwise.
///
/// `samples` are the same line's points taken at even parameters; a caller that has them already
/// passes them rather than evaluating the line twice.
fn fitted_line(
    at: &impl Fn(f64) -> Point3,
    tolerance: Tolerance,
    samples: &[Point3],
) -> Option<CurveDef> {
    if samples.len() >= 17
        && let Some((centre, normal, radius)) = circumcircle(samples[0], samples[8], samples[16])
    {
        let admitted = (tolerance.linear * 100.0).max(radius * 1e-7);
        let on_circle = samples.iter().all(|point| {
            let offset = Vector3::from(*point) - Vector3::from(centre);
            ((offset - normal * offset.dot(normal)).length() - radius).abs()
                + offset.dot(normal).abs()
                <= admitted
        });
        if on_circle {
            let start = CurveDef::angle_of(centre, normal, samples[0]);
            return Some(CurveDef::Circle {
                centre,
                normal,
                radius,
                start,
                span: std::f64::consts::TAU,
            });
        }
    }
    // A line that is neither a straight run nor a circle is the surface's own parameter line, fitted
    // to the tolerance this operation is graded at.
    crate::nurbs_ops::fit_cubic_curve(at, (tolerance.linear * 0.1).max(1e-12), 128)
        .ok()
        .map(CurveDef::Nurbs)
}

/// A circle through three points, with the normal of the plane they span.
fn circumcircle(a: Point3, b: Point3, c: Point3) -> Option<(Point3, Vector3, f64)> {
    let ab = Vector3::from(b) - Vector3::from(a);
    let ac = Vector3::from(c) - Vector3::from(a);
    let normal = ab.cross(ac).normalized()?;
    let along = ab.normalized()?;
    let across = normal.cross(along);
    let (bx, cx, cy) = (ab.length(), ac.dot(along), ac.dot(across));
    if cy.abs() <= f64::MIN_POSITIVE || bx <= f64::MIN_POSITIVE {
        return None;
    }
    let x = bx * 0.5;
    let y = (cx * cx + cy * cy - bx * cx) / (2.0 * cy);
    let centre = a + (along * x + across * y);
    Some((centre, normal, centre.distance(a)))
}

// ---------------------------------------------------------------------------------------------
// Broad phase
// ---------------------------------------------------------------------------------------------

/// The box of every face, read from the triangles its own surface already meshes to.
fn face_bounds(
    body: &Body,
    faces: &[EntityId],
    tolerance: Tolerance,
) -> Result<Vec<Aabb3>, KernelError> {
    let meshed = tessellate::tessellate_faces(body, tolerance)?;
    let mut boxes: BTreeMap<u64, Aabb3> = BTreeMap::new();
    for (face, triangles) in &meshed {
        let points = triangles
            .iter()
            .flat_map(|triangle| [triangle.a, triangle.b, triangle.c]);
        if let Some(box_) = Aabb3::from_points(points) {
            boxes.insert(face.value(), box_);
        }
    }
    let mut out = Vec::with_capacity(faces.len());
    for face in faces {
        let Some(box_) = boxes.get(&face.value()).copied() else {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Union),
                format!("face {} has no mesh this build can bound", face.value()),
            ));
        };
        out.push(box_.expanded(tolerance.linear * 4.0));
    }
    Ok(out)
}

fn overlapping_pairs(left: &[Aabb3], right: &[Aabb3]) -> Vec<(usize, usize)> {
    let items = |boxes: &[Aabb3]| {
        boxes
            .iter()
            .enumerate()
            .map(|(index, box_)| (index, *box_))
            .collect::<Vec<_>>()
    };
    let tree_left = Bvh::build(&items(left));
    let tree_right = Bvh::build(&items(right));
    tree_left.overlap_pairs(&tree_right)
}

// ---------------------------------------------------------------------------------------------
// Parameter domains
// ---------------------------------------------------------------------------------------------

/// The parameter box an intersection is solved inside.
///
/// A stated domain is used as it stands. A face without one is read from its own rims: a periodic
/// surface turns a whole turn, and the non-periodic direction is bounded by where its rims sit. A
/// rim at one latitude says which side of it the face lies on through its winding — a hemisphere
/// bounded by its equator is the half above or below it, not the whole sphere.
fn face_domain(body: &Body, face: &Face, tolerance: Tolerance) -> Option<Domain> {
    if let Some(domain) = face.domain {
        return Some(domain);
    }
    let surface = body.surface(face.surface)?;
    let mut low = Point2::new(f64::INFINITY, f64::INFINITY);
    let mut high = Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut directed_u = 0.0;
    let mut directed_v = 0.0;
    let mut stated = false;
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let Some(pcurve) = coedge
                .pcurve
                .clone()
                .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge))
            else {
                continue;
            };
            stated = true;
            let from = pcurve.point_at(0.0);
            let to = pcurve.point_at(1.0);
            let mut delta_u = to.x - from.x;
            if let Some(period) = surface_period_u(surface, tolerance)
                && delta_u.abs() > period.abs() * 0.75
            {
                delta_u = delta_u.signum() * period.abs();
            }
            let walk = if coedge.sense == Sense::Forward {
                1.0
            } else {
                -1.0
            };
            directed_u += delta_u * walk;
            directed_v += (to.y - from.y) * walk;
            for step in 0..=8 {
                let point = pcurve.point_at(step as f64 / 8.0);
                low.x = low.x.min(point.x);
                low.y = low.y.min(point.y);
                high.x = high.x.max(point.x);
                high.y = high.y.max(point.y);
            }
        }
    }
    if !stated {
        return natural_domain(surface);
    }
    let (period_u, period_v) = surface.period();
    let u0 = low.x;
    let mut u1 = high.x;
    let mut v0 = low.y;
    let mut v1 = high.y;
    if let Some(period) = period_u {
        let width = (u1 - u0).abs();
        if width < period.abs() * 0.75 {
            u1 = u0 + period.abs();
        }
    }
    if (v1 - v0).abs() <= tolerance.linear {
        // A rim at one latitude: the winding says which side of it the face lies on, and the
        // surface says how far that side reaches.
        let sense = if face.sense == Sense::Forward {
            1.0
        } else {
            -1.0
        };
        let sign_u = if directed_u.abs() > 0.0 {
            directed_u.signum()
        } else {
            1.0
        };
        let sign = if directed_v.abs() > 0.0 {
            directed_v.signum()
        } else {
            sign_u * sense
        };
        let reach = body.extent().max(tolerance.linear * 100.0);
        match surface {
            SurfaceDef::Sphere { .. } => {
                if sign >= 0.0 {
                    v1 = std::f64::consts::FRAC_PI_2;
                } else {
                    v0 = -std::f64::consts::FRAC_PI_2;
                }
            }
            _ => {
                if sign >= 0.0 {
                    v1 = v0 + reach;
                } else {
                    v0 = v1 - reach;
                }
            }
        }
    }
    if let Some(period) = period_v
        && (v1 - v0).abs() < period.abs() * 0.75
    {
        v1 = v0 + period.abs();
    }
    Some(Domain::new(u0, u1, v0, v1))
}

fn natural_domain(surface: &SurfaceDef) -> Option<Domain> {
    match surface {
        SurfaceDef::Plane { .. } => None,
        SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } => {
            Some(Domain::new(0.0, std::f64::consts::TAU, -1.0, 1.0))
        }
        SurfaceDef::Sphere { .. } => Some(Domain::new(
            0.0,
            std::f64::consts::TAU,
            -std::f64::consts::FRAC_PI_2,
            std::f64::consts::FRAC_PI_2,
        )),
        SurfaceDef::Torus { .. } => Some(Domain::new(
            0.0,
            std::f64::consts::TAU,
            0.0,
            std::f64::consts::TAU,
        )),
        SurfaceDef::Nurbs(surface) => {
            let ([u0, u1], [v0, v1]) = surface.domain();
            Some(Domain::new(u0, u1, v0, v1))
        }
        SurfaceDef::Extrusion { .. } | SurfaceDef::Revolution { .. } => {
            Some(Domain::new(0.0, 1.0, 0.0, 1.0))
        }
        SurfaceDef::Offset { base, .. } => natural_domain(base),
    }
}

// ---------------------------------------------------------------------------------------------
// Imprinting
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone)]
struct WorkFace {
    origin: usize,
    sheet: Option<usize>,
    face: EntityId,
    probe: Option<Point3>,
}

fn split_side(
    _side: Side,
    body: &Body,
    faces: &[EntityId],
    cuts: &[Vec<SplitCurve>],
    sheets: &mut Vec<Body>,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Vec<WorkFace>, KernelError> {
    let mut work = Vec::new();
    for (index, face) in faces.iter().enumerate() {
        let id = *face;
        let Some(stated) = body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .find(|face| face.id == id)
        else {
            continue;
        };
        if cuts[index].is_empty() {
            work.push(WorkFace {
                origin: index,
                sheet: None,
                face: id,
                probe: None,
            });
            continue;
        }
        let sheet_tolerance = Tolerance {
            linear: body
                .edges
                .iter()
                .map(|edge| edge.tolerance.linear)
                .chain(
                    body.shells
                        .iter()
                        .flat_map(|shell| &shell.faces)
                        .map(|face| face.tolerance.linear),
                )
                .chain(body.vertices.iter().map(|vertex| vertex.tolerance.linear))
                .fold(tolerance.linear, f64::max)
                * 10.0,
            ..tolerance
        };
        let dome = is_dome(body, stated);
        let sphere_dome_axis = if dome
            && matches!(
                body.surface(stated.surface),
                Some(SurfaceDef::Sphere { .. })
            ) {
            loop_circle(body, &stated.loops[0], tolerance).and_then(|(_, curve)| match curve {
                CurveDef::Circle {
                    centre,
                    normal,
                    span,
                    ..
                } => normal.normalized().map(|axis| {
                    let sign = if stated.sense == Sense::Forward {
                        1.0
                    } else {
                        -1.0
                    };
                    (centre, axis * span.signum() * sign)
                }),
                _ => None,
            })
        } else {
            None
        };
        let step = rim_extent(body, stated).map_or(tolerance.linear, |extent| extent * 1e-3);
        let mut exact: Vec<SplitCurve> = cuts[index]
            .iter()
            .filter(|cut| {
                if let Some((centre, dome_axis)) = sphere_dome_axis {
                    (0..=8).any(|k| {
                        let pt = cut.curve_3d.point_at(k as f64 / 8.0);
                        (Vector3::from(pt) - Vector3::from(centre)).dot(dome_axis)
                            > tolerance.linear
                    })
                } else {
                    cut_through_face(body, stated, &cut.pcurve, step, tolerance)
                }
            })
            .map(|cut| exact_cut(body, stated, cut, tolerance).unwrap_or_else(|| cut.clone()))
            .collect();
        if exact.is_empty() {
            work.push(WorkFace {
                origin: index,
                sheet: None,
                face: id,
                probe: None,
            });
            continue;
        }
        exact.dedup_by(|one, other| {
            curve_direction(&one.curve_3d, &other.curve_3d, tolerance).is_some()
        });
        let band = if matches!(
            body.surface(stated.surface),
            Some(SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. })
        ) {
            split_band_levels(body, stated, &exact, tolerance)?
        } else {
            None
        };
        let (sheet, subfaces) = if let Some((sheet, faces)) = band {
            (sheet, faces)
        } else if dome {
            match split_dome(body, stated, &exact, sheet_tolerance)? {
                Some((sheet, faces)) => (sheet, faces),
                None => {
                    // Every cut the face received lies on its own rim: it splits nothing.
                    work.push(WorkFace {
                        origin: index,
                        sheet: None,
                        face: id,
                        probe: None,
                    });
                    continue;
                }
            }
        } else {
            let split = match split_face(body, id, &exact, tolerance) {
                Ok(split) => Ok(split),
                Err(first) => match split_face(body, id, &cuts[index], sheet_tolerance) {
                    Ok(split) => Ok(split),
                    Err(_) => Err(first),
                },
            };
            match split {
                Ok(split) => (split.sheet, split.face_ids),
                Err(crate::face_split::FaceSplitError::NoOpSplit) => {
                    // The cuts lie on the face's own boundary or outside it: nothing was divided,
                    // and the face passes through whole.
                    work.push(WorkFace {
                        origin: index,
                        sheet: None,
                        face: id,
                        probe: None,
                    });
                    continue;
                }
                Err(error) => {
                    return Err(KernelError::unsupported(
                        Capability::Boolean(operation),
                        format!("face {} could not be imprinted: {error}", id.value()),
                    ));
                }
            }
        };
        let mut sheet = sheet;
        rewrite_band_sheet(&mut sheet, tolerance);
        if matches!(
            body.surface(stated.surface),
            Some(SurfaceDef::Torus { .. } | SurfaceDef::Revolution { .. })
        ) {
            let ids: Vec<EntityId> = subfaces.clone();
            for id in ids {
                let found = sheet
                    .shells
                    .iter()
                    .flat_map(|shell| &shell.faces)
                    .find(|face| face.id == id && face.domain.is_none())
                    .cloned();
                let Some(found) = found else {
                    continue;
                };
                let Some(box_) = stated_box(&sheet, &found, tolerance) else {
                    continue;
                };
                if let Some(stored) = sheet
                    .shells
                    .iter_mut()
                    .flat_map(|shell| &mut shell.faces)
                    .find(|face| face.id == id)
                {
                    stored.domain = Some(box_);
                }
            }
        }
        let slot = sheets.len();
        sheets.push(sheet);
        for subface in subfaces {
            let probe = if dome {
                dome_cell_probe(&sheets[slot], subface, tolerance)
            } else {
                sheet_face_probe(&sheets[slot], subface, tolerance)
            };
            work.push(WorkFace {
                origin: index,
                sheet: Some(slot),
                face: subface,
                probe,
            });
        }
    }
    Ok(work)
}

/// Whether a face's whole boundary is one closing circular rim on a dome whose chart has no stated height.
fn is_dome(body: &Body, face: &Face) -> bool {
    if face.loops.len() != 1 || face.loops[0].internal {
        return false;
    }
    let coedges = &face.loops[0].coedges;
    if coedges.len() == 1 {
        let coedge = &coedges[0];
        return body
            .edge(coedge.edge)
            .is_some_and(|edge| edge.vertices[0] == edge.vertices[1]);
    }
    !coedges.is_empty()
        && matches!(body.surface(face.surface), Some(SurfaceDef::Sphere { .. }))
        && loop_circle(body, &face.loops[0], body.tolerance).is_some()
}

/// Split a dome across the cuts that reach it: a cell per side of an open cut, or a cap and its
/// remaining annulus for a closed one.
///
/// The chart of a dome has one rim and a degenerate pole, so there is no rectangle to imprint in.
/// The cells are stated from the curves that already exist — the cut and the rim arcs between its
/// ends — with the rim walked the way the face walks it, which keeps both cells on the material's
/// side of the parameter plane.
fn split_dome(
    body: &Body,
    face: &Face,
    cuts: &[SplitCurve],
    tolerance: Tolerance,
) -> Result<Option<(Body, Vec<EntityId>)>, KernelError> {
    let refuse = |reason: &str| {
        KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Union),
            format!(
                "the dome face {} could not be split: {reason}",
                face.id.value()
            ),
        )
    };
    let single_rim = if face.loops[0].coedges.len() == 1 {
        let coedge = &face.loops[0].coedges[0];
        let Some(rim_edge) = body.edge(coedge.edge) else {
            return Ok(None);
        };
        let Some(rim_curve) = body.curve(rim_edge.curve).cloned() else {
            return Ok(None);
        };
        let CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } = rim_curve
        else {
            return Ok(None);
        };
        let Some(rim_pcurve) = coedge
            .pcurve
            .clone()
            .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge))
        else {
            return Ok(None);
        };
        Some((
            centre,
            normal,
            radius,
            start,
            span,
            coedge.sense,
            rim_pcurve,
        ))
    } else {
        None
    };
    let (centre, normal, radius) = if let Some((centre, normal, radius, ..)) = single_rim {
        (centre, normal, radius)
    } else {
        let Some((
            _,
            CurveDef::Circle {
                centre,
                normal,
                radius,
                ..
            },
        )) = loop_circle(body, &face.loops[0], tolerance)
        else {
            return Ok(None);
        };
        (centre, normal, radius)
    };
    let surface = body
        .surfaces
        .get(face.surface.0)
        .cloned()
        .ok_or_else(|| refuse("it names no surface"))?;
    let admitted = tolerance.linear * 100.0;
    // A cut that lies on the rim is the rim: it divides nothing.
    let live: Vec<&SplitCurve> = cuts
        .iter()
        .filter(|cut| {
            !(0..=8).all(|step| {
                let point = cut.curve_3d.point_at(step as f64 / 8.0);
                on_circle(point, centre, normal, radius, admitted)
            })
        })
        .collect();
    if live.is_empty() {
        return Ok(None);
    }
    let joined;
    let cut: &SplitCurve = if live.len() > 1 {
        match join_dome_cuts(&live, &surface, tolerance) {
            Some(stated) => {
                joined = stated;
                &joined
            }
            None => {
                return Err(refuse(
                    "more than one cut reaches a dome, and they are not one arc",
                ));
            }
        }
    } else {
        live[0]
    };
    let p1 = cut.curve_3d.point_at(0.0);
    let p2 = cut.curve_3d.point_at(1.0);
    let closed_cut = cut.closed
        || (p1.distance(p2) <= admitted && !on_circle(p1, centre, normal, radius, admitted));
    if closed_cut {
        return Ok(Some(closed_dome(body, &surface, face, cut, tolerance)?));
    }
    if !on_circle(p1, centre, normal, radius, admitted)
        || !on_circle(p2, centre, normal, radius, admitted)
    {
        return Err(refuse(
            "an open cut ends off the rim, which is not a dome split",
        ));
    }
    let Some((centre, normal, radius, start, span, rim_sense, rim_pcurve)) = single_rim else {
        return split_multi_arc_open_dome(body, &surface, face, cut, admitted, tolerance).map(Some);
    };
    // The direction the face walks its rim, so both cells keep the material on the same side.
    let (d_start, d_span) = if rim_sense == Sense::Forward {
        (start, span)
    } else {
        (start + span, -span)
    };
    let parameter = |point: Point3| {
        let angle = CurveDef::angle_of(centre, normal, point);
        ((angle - d_start) / d_span).rem_euclid(1.0)
    };
    let (t1, t2) = (parameter(p1), parameter(p2));
    let delta = (t1 - t2).rem_euclid(1.0);
    if delta <= 1e-9 || delta >= 1.0 - 1e-9 {
        return Err(refuse("the cut's two ends are one point of the rim"));
    }
    let rim_direction = if rim_sense == Sense::Forward {
        rim_pcurve
    } else {
        pcurve_reversed(&rim_pcurve)
    };
    let Some((arc_a, arc_b)) = rim_arc(&rim_direction, t2, t1, t1, 1.0 - delta) else {
        return Err(refuse("the rim's chart is not a line this closure can cut"));
    };

    let mut sheet = SheetParts::new(surface, None, face.sense, face.tolerance, tolerance);
    let v1 = sheet.vertex(p1);
    let v2 = sheet.vertex(p2);
    let cut_edge = sheet.edge(cut.curve_3d.clone(), [v1, v2]);
    sheet.pcurves.insert(cut_edge, cut.pcurve.clone());
    let edge_a = sheet.edge(
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start: d_start + d_span * t2,
            span: d_span * delta,
        },
        [v2, v1],
    );
    sheet.pcurves.insert(edge_a, arc_a);
    let edge_b = sheet.edge(
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start: d_start + d_span * t1,
            span: d_span * (1.0 - delta),
        },
        [v1, v2],
    );
    sheet.pcurves.insert(edge_b, arc_b);
    let first = sheet.face(vec![(
        vec![(edge_a, Sense::Forward), (cut_edge, Sense::Forward)],
        false,
    )]);
    let second = sheet.face(vec![(
        vec![(edge_b, Sense::Forward), (cut_edge, Sense::Reversed)],
        false,
    )]);
    Ok(Some((sheet.finish(), vec![first, second])))
}

/// The pieces of a dome's own rim stated as the one arc they are.
///
/// A march can stop and start again along the same circle, leaving several pieces of one cut. On a
/// dome only one arc reaches it, so the pieces are chained by their shared ends and re-stated as
/// the single circle arc between the two ends that occur once.
fn join_dome_cuts(
    cuts: &[&SplitCurve],
    surface: &SurfaceDef,
    tolerance: Tolerance,
) -> Option<SplitCurve> {
    let mut samples: Vec<Point3> = Vec::new();
    for cut in cuts {
        for step in 0..=8 {
            let point = cut.curve_3d.point_at(step as f64 / 8.0);
            if samples
                .last()
                .is_none_or(|last: &Point3| last.distance(point) > tolerance.linear)
            {
                samples.push(point);
            }
        }
    }
    if samples.len() < 6 {
        return None;
    }
    let count = samples.len();
    let mut circle = None;
    for offset in 0..3 {
        let one = samples[offset % count];
        let two = samples[(count / 3 + offset) % count];
        let three = samples[(2 * count / 3 + offset) % count];
        if let Some(found) = circumcircle(one, two, three) {
            let (centre, normal, radius) = found;
            let admitted = (tolerance.linear * 100.0).max(radius * 1e-6);
            if samples
                .iter()
                .all(|point| on_circle(*point, centre, normal, radius, admitted))
            {
                circle = Some((centre, normal, radius));
                break;
            }
        }
    }
    let (centre, normal, radius) = circle?;
    // The arc is the samples' own span: the one gap between neighbours that they do not occupy.
    let mut angles: Vec<f64> = samples
        .iter()
        .map(|point| CurveDef::angle_of(centre, normal, *point))
        .collect();
    angles.sort_by(|one, other| one.total_cmp(other));
    let mut gap = (0.0, 0.0);
    for index in 0..angles.len() {
        let next = (index + 1) % angles.len();
        let mut width = angles[next] - angles[index];
        if next == 0 {
            width += std::f64::consts::TAU;
        }
        if width > gap.0 {
            gap = (width, angles[next]);
        }
    }
    let endpoint_snap = (tolerance.linear * 100.0).max(radius * 1e-4);
    let endpoints: Vec<Point3> = cuts
        .iter()
        .flat_map(|cut| [cut.curve_3d.point_at(0.0), cut.curve_3d.point_at(1.0)])
        .collect();
    let all_endpoints_paired = !endpoints.is_empty()
        && endpoints.iter().enumerate().all(|(i, p)| {
            endpoints
                .iter()
                .enumerate()
                .any(|(j, q)| j != i && p.distance(*q) <= endpoint_snap)
        });
    if all_endpoints_paired && gap.0 < 0.5 {
        let curve = CurveDef::Circle {
            centre,
            normal,
            radius,
            start: gap.1,
            span: std::f64::consts::TAU,
        };
        let pcurve = sampled_pcurve(surface, &curve, tolerance)?;
        return Some(SplitCurve::new(curve, pcurve, true));
    }
    let span = std::f64::consts::TAU - gap.0;
    if span <= 1e-9 {
        return None;
    }
    let curve = CurveDef::Circle {
        centre,
        normal,
        radius,
        start: gap.1,
        span,
    };
    let pcurve = sampled_pcurve(surface, &curve, tolerance)?;
    Some(SplitCurve::new(curve, pcurve, false))
}

/// A dome cut by one closed curve: the cap inside it and the annulus around it.
fn closed_dome(
    body: &Body,
    surface: &SurfaceDef,
    face: &Face,
    cut: &SplitCurve,
    tolerance: Tolerance,
) -> Result<(Body, Vec<EntityId>), KernelError> {
    let mut curve = cut.curve_3d.clone();
    let mut pcurve = cut.pcurve.clone();
    // The cap's loop runs counter-clockwise in the chart, so its interior is the cap itself.
    if pcurve_area(&pcurve) < 0.0
        && let Some(flipped) = curve_reversed(&curve)
    {
        curve = flipped;
        pcurve = pcurve_reversed(&pcurve);
    }
    let domain = if matches!(surface, SurfaceDef::Sphere { .. }) {
        None
    } else {
        face.domain
    };
    let mut sheet = SheetParts::new(
        surface.clone(),
        domain,
        face.sense,
        face.tolerance,
        tolerance,
    );
    let mut outer_coedges = Vec::with_capacity(face.loops[0].coedges.len());
    for coedge in chain_coedges(body, &face.loops[0].coedges) {
        let Some(rim_edge) = body.edge(coedge.edge) else {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Union),
                format!("the dome face {} rim edge is missing", face.id.value()),
            ));
        };
        let Some(rim_curve) = body.curve(rim_edge.curve).cloned() else {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Union),
                format!("the dome face {} rim curve is missing", face.id.value()),
            ));
        };
        let v0 = body
            .vertex(rim_edge.vertices[0])
            .map(|vertex| vertex.point)
            .unwrap_or_else(|| rim_curve.point_at(0.0));
        let v1 = body
            .vertex(rim_edge.vertices[1])
            .map(|vertex| vertex.point)
            .unwrap_or_else(|| rim_curve.point_at(1.0));
        let start_vertex = sheet.vertex(v0);
        let end_vertex = if rim_edge.vertices[0] == rim_edge.vertices[1] {
            start_vertex
        } else {
            sheet.vertex(v1)
        };
        let edge_id = sheet.edge(rim_curve, [start_vertex, end_vertex]);
        if let Some(rim_pcurve) = coedge
            .pcurve
            .clone()
            .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge))
        {
            sheet.pcurves.insert(edge_id, rim_pcurve);
        }
        outer_coedges.push((edge_id, coedge.sense));
    }
    let start = curve.point_at(0.0);
    let vertex = sheet.vertex(start);
    let cut_edge = sheet.edge(curve, [vertex, vertex]);
    sheet.pcurves.insert(cut_edge, pcurve);
    let cap = sheet.face(vec![(vec![(cut_edge, Sense::Forward)], false)]);
    let annulus = sheet.face(vec![
        (outer_coedges, false),
        (vec![(cut_edge, Sense::Reversed)], true),
    ]);
    Ok((sheet.finish(), vec![cap, annulus]))
}

/// Split a dome whose outer rim is formed by multiple circular arcs across one open cut.
fn split_multi_arc_open_dome(
    body: &Body,
    surface: &SurfaceDef,
    face: &Face,
    cut: &SplitCurve,
    admitted: f64,
    tolerance: Tolerance,
) -> Result<(Body, Vec<EntityId>), KernelError> {
    let refuse = |reason: &str| {
        KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Union),
            format!(
                "the dome face {} could not be split: {reason}",
                face.id.value()
            ),
        )
    };
    struct ArcPiece {
        centre: Point3,
        normal: Vector3,
        radius: f64,
        d_start: f64,
        d_span: f64,
        start: Point3,
        end: Point3,
        pcurve: Option<PCurve>,
    }
    let mut pieces: Vec<ArcPiece> = Vec::with_capacity(face.loops[0].coedges.len());
    for coedge in chain_coedges(body, &face.loops[0].coedges) {
        let rim_edge = body
            .edge(coedge.edge)
            .ok_or_else(|| refuse("rim edge missing"))?;
        let Some(CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        }) = body.curve(rim_edge.curve).cloned()
        else {
            return Err(refuse("non-circular arc on dome rim"));
        };
        let (d_start, d_span) = if coedge.sense == Sense::Forward {
            (start, span)
        } else {
            (start + span, -span)
        };
        let directed = CurveDef::Circle {
            centre,
            normal,
            radius,
            start: d_start,
            span: d_span,
        };
        let dir_pcurve = coedge
            .pcurve
            .clone()
            .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge))
            .map(|pc| {
                if coedge.sense == Sense::Forward {
                    pc
                } else {
                    pcurve_reversed(&pc)
                }
            });
        pieces.push(ArcPiece {
            centre,
            normal,
            radius,
            d_start,
            d_span,
            start: directed.point_at(0.0),
            end: directed.point_at(1.0),
            pcurve: dir_pcurve,
        });
    }
    let split_at = |pieces: &mut Vec<ArcPiece>, target: Point3| -> Option<usize> {
        for (idx, piece) in pieces.iter().enumerate() {
            if piece.start.distance(target) <= admitted {
                return Some(idx);
            }
        }
        for idx in 0..pieces.len() {
            let piece = &pieces[idx];
            let angle = CurveDef::angle_of(piece.centre, piece.normal, target);
            let s = ((angle - piece.d_start) / piece.d_span)
                .rem_euclid(std::f64::consts::TAU / piece.d_span.abs());
            if s > 1e-6 && s < 1.0 - 1e-6 {
                let c = CurveDef::Circle {
                    centre: piece.centre,
                    normal: piece.normal,
                    radius: piece.radius,
                    start: piece.d_start,
                    span: piece.d_span,
                };
                if c.point_at(s).distance(target) <= admitted {
                    let (pc1, pc2) = match &piece.pcurve {
                        Some(pc) => rim_arc(pc, 0.0, s, s, 1.0 - s)
                            .map(|(a, b)| (Some(a), Some(b)))
                            .unwrap_or((None, None)),
                        None => (None, None),
                    };
                    let mid = target;
                    let first = ArcPiece {
                        centre: piece.centre,
                        normal: piece.normal,
                        radius: piece.radius,
                        d_start: piece.d_start,
                        d_span: piece.d_span * s,
                        start: piece.start,
                        end: mid,
                        pcurve: pc1,
                    };
                    let second = ArcPiece {
                        centre: piece.centre,
                        normal: piece.normal,
                        radius: piece.radius,
                        d_start: piece.d_start + piece.d_span * s,
                        d_span: piece.d_span * (1.0 - s),
                        start: mid,
                        end: piece.end,
                        pcurve: pc2,
                    };
                    pieces.splice(idx..=idx, [first, second]);
                    return Some(idx + 1);
                }
            }
        }
        None
    };
    let p1 = cut.curve_3d.point_at(0.0);
    let p2 = cut.curve_3d.point_at(1.0);
    if p1.distance(p2) <= admitted {
        return Err(refuse("the cut's two ends are one point of the rim"));
    }
    split_at(&mut pieces, p1).ok_or_else(|| refuse("cut start misses dome rim"))?;
    let idx2 = split_at(&mut pieces, p2).ok_or_else(|| refuse("cut end misses dome rim"))?;
    let idx1 = pieces
        .iter()
        .position(|piece| piece.start.distance(p1) <= admitted)
        .ok_or_else(|| refuse("cut start index lost"))?;
    if idx1 == idx2 {
        return Err(refuse("the cut's two ends are one point of the rim"));
    }
    let domain = if matches!(surface, SurfaceDef::Sphere { .. }) {
        None
    } else {
        face.domain
    };
    let mut sheet = SheetParts::new(
        surface.clone(),
        domain,
        face.sense,
        face.tolerance,
        tolerance,
    );
    let v1 = sheet.vertex(p1);
    let v2 = sheet.vertex(p2);
    let cut_edge = sheet.edge(cut.curve_3d.clone(), [v1, v2]);
    sheet.pcurves.insert(cut_edge, cut.pcurve.clone());
    let mut edge_ids = Vec::with_capacity(pieces.len());
    for (idx, piece) in pieces.iter().enumerate() {
        let next_idx = (idx + 1) % pieces.len();
        let sv = if idx == idx1 {
            v1
        } else if idx == idx2 {
            v2
        } else {
            sheet.vertex(piece.start)
        };
        let ev = if next_idx == idx1 {
            v1
        } else if next_idx == idx2 {
            v2
        } else {
            sheet.vertex(piece.end)
        };
        let curve = CurveDef::Circle {
            centre: piece.centre,
            normal: piece.normal,
            radius: piece.radius,
            start: piece.d_start,
            span: piece.d_span,
        };
        let eid = sheet.edge(curve, [sv, ev]);
        if let Some(pc) = &piece.pcurve {
            sheet.pcurves.insert(eid, pc.clone());
        }
        edge_ids.push(eid);
    }
    let n = edge_ids.len();
    let mut loop_a = Vec::new();
    let mut cur = idx2;
    while cur != idx1 {
        loop_a.push((edge_ids[cur], Sense::Forward));
        cur = (cur + 1) % n;
    }
    loop_a.push((cut_edge, Sense::Forward));
    let mut loop_b = Vec::new();
    let mut cur = idx1;
    while cur != idx2 {
        loop_b.push((edge_ids[cur], Sense::Forward));
        cur = (cur + 1) % n;
    }
    loop_b.push((cut_edge, Sense::Reversed));
    let first = sheet.face(vec![(loop_a, false)]);
    let second = sheet.face(vec![(loop_b, false)]);
    Ok((sheet.finish(), vec![first, second]))
}

/// The line chart of the two rim arcs an open cut leaves between its ends.
fn rim_arc(
    pcurve: &PCurve,
    t2: f64,
    t1: f64,
    _t1_end: f64,
    _second: f64,
) -> Option<(PCurve, PCurve)> {
    let straight = match pcurve {
        PCurve::Line2 { .. } => true,
        PCurve::Nurbs2(spline) => spline.degree == 1,
        _ => false,
    };
    if !straight {
        return None;
    }
    let slope = pcurve.point_at(1.0).x - pcurve.point_at(0.0).x;
    let lift = |t: f64, from: f64| {
        let mut point = pcurve.point_at(t);
        if t < from {
            point.x += slope.signum() * slope.abs();
        }
        point
    };
    let a_from = pcurve.point_at(t2);
    let a_to = lift(t1, t2);
    let b_from = pcurve.point_at(t1);
    let b_to = lift(t2, t1);
    Some((
        PCurve::Line2 {
            from: a_from,
            to: a_to,
        },
        PCurve::Line2 {
            from: b_from,
            to: b_to,
        },
    ))
}

fn pcurve_area(pcurve: &PCurve) -> f64 {
    let mut area = 0.0;
    let mut previous = pcurve.point_at(0.0);
    for step in 1..=32 {
        let point = pcurve.point_at(step as f64 / 32.0);
        area += previous.x * point.y - point.x * previous.y;
        previous = point;
    }
    area * 0.5
}

fn on_circle(point: Point3, centre: Point3, normal: Vector3, radius: f64, admitted: f64) -> bool {
    let offset = Vector3::from(point) - Vector3::from(centre);
    let axis = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let radial = (offset - axis * offset.dot(axis)).length();
    (radial - radius).abs() + offset.dot(axis).abs() <= admitted
}

fn curve_reversed(curve: &CurveDef) -> Option<CurveDef> {
    match curve {
        CurveDef::Line { .. } => Some(CurveDef::line(curve.point_at(1.0), curve.point_at(0.0))),
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => Some(CurveDef::Circle {
            centre: *centre,
            normal: *normal,
            radius: *radius,
            start: start + span,
            span: -span,
        }),
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => Some(CurveDef::Ellipse {
            centre: *centre,
            normal: *normal,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span,
            span: -span,
        }),
        CurveDef::Nurbs(spline) => {
            let total = spline.knots.first().copied().unwrap_or(0.0)
                + spline.knots.last().copied().unwrap_or(1.0);
            Some(CurveDef::Nurbs(cadio_model::NurbsCurve {
                degree: spline.degree,
                control: spline.control.iter().rev().copied().collect(),
                weights: spline.weights.iter().rev().copied().collect(),
                knots: spline.knots.iter().rev().map(|knot| total - knot).collect(),
            }))
        }
        CurveDef::CylinderSeam { .. } => None,
    }
}

/// The pieces of a split face, stated before the body is closed.
struct SheetParts {
    builder: Builder,
    surface: SurfaceDef,
    sense: Sense,
    domain: Option<Domain>,
    vertices: Vec<Vertex>,
    curves: Vec<CurveDef>,
    edges: Vec<Edge>,
    pcurves: BTreeMap<EntityId, PCurve>,
    faces_out: Vec<Face>,
    face_tolerance: Tolerance,
    tolerance: Tolerance,
}

impl SheetParts {
    fn new(
        surface: SurfaceDef,
        domain: Option<Domain>,
        sense: Sense,
        face_tolerance: Tolerance,
        tolerance: Tolerance,
    ) -> Self {
        Self {
            builder: Builder::new(),
            surface,
            domain,
            sense,
            vertices: Vec::new(),
            curves: Vec::new(),
            edges: Vec::new(),
            pcurves: BTreeMap::new(),
            faces_out: Vec::new(),
            face_tolerance,
            tolerance,
        }
    }

    fn vertex(&mut self, point: Point3) -> EntityId {
        if let Some(found) = self.vertices.iter().find(|vertex| vertex.point == point) {
            return found.id;
        }
        let id = self.builder.id();
        self.vertices.push(Vertex {
            id,
            point,
            tolerance: self.tolerance,
        });
        id
    }

    fn edge(&mut self, curve: CurveDef, vertices: [EntityId; 2]) -> EntityId {
        self.curves.push(curve);
        let index = self.curves.len() - 1;
        let id = self.builder.id();
        self.edges.push(Edge {
            id,
            curve: CurveRef(index),
            vertices,
            tolerance: self.tolerance,
        });
        id
    }

    fn face(&mut self, loops: Vec<(Vec<(EntityId, Sense)>, bool)>) -> EntityId {
        let id = self.builder.id();
        let loops = loops
            .into_iter()
            .map(|(coedges, internal)| Loop {
                internal,
                split: None,
                coedges: coedges
                    .into_iter()
                    .map(|(edge, sense)| Coedge {
                        pcurve: self.pcurves.get(&edge).cloned(),
                        edge,
                        sense,
                    })
                    .collect(),
            })
            .collect();
        self.faces_out.push(Face {
            id,
            surface: SurfaceRef(0),
            sense: self.sense,
            loops,
            domain: self.domain,
            tolerance: self.face_tolerance,
        });
        id
    }

    fn finish(mut self) -> Body {
        let mut vertices = self.vertices;
        let mut edges = self.edges;
        vertices.sort_by_key(|vertex| vertex.id.value());
        edges.sort_by_key(|edge| edge.id.value());
        let mut body = Body {
            kind: BodyKind::Sheet,
            id: self.builder.id(),
            tolerance: self.tolerance,
            sweep: None,
            shells: vec![Shell {
                faces: self.faces_out,
            }],
            edges,
            vertices,
            surfaces: vec![self.surface],
            curves: self.curves,
        };
        crate::pcurve::fill_pcurves(&mut body);
        body
    }
}

/// Whether two coincident patches share area, rather than meeting along a boundary.
///
/// The surface classifier states one surface and the pair's box states that they touch; only the
/// trims can say whether one face's inside is the other's. Two readings say yes: a point well
/// inside one face that the other carries, and a rim of either face that runs through the other.
/// The second is what a **partial** overlap states — two blocks slid along one axis share four
/// walls over part of their area, and neither face's middle is inside the other.
fn patches_really_overlap(
    first: &Body,
    one: &Face,
    second: &Body,
    other: &Face,
    tolerance: Tolerance,
) -> bool {
    for (body, face, partner_body, partner_face) in
        [(first, one, second, other), (second, other, first, one)]
    {
        if let Some((point, _)) = sample_interior_point(body, face, tolerance)
            && let Some(surface) = partner_body.surface(partner_face.surface)
            && let Some(projection) =
                surface.closest_point(point, partner_face.domain, tolerance.linear.max(1e-9))
            && projection.distance <= (tolerance.linear * 100.0).max(1e-9)
            && crate::classify::point_in_face_uv(
                partner_body,
                partner_face,
                (projection.u, projection.v),
                tolerance,
            )
        {
            return true;
        }
    }
    !rims_into(second, other, first, one, tolerance).is_empty()
        || !rims_into(first, one, second, other, tolerance).is_empty()
}

/// The rims of one face that run through another: the cuts a coincident pair states on it.
///
/// A coplanar pair states no curve of its own — the two patches are one surface — so the only
/// places the overlap can end are the other face's boundary. A rim that runs along this face's own
/// boundary divides nothing, and the whole-face case states no cut at all.
fn rims_into(
    body: &Body,
    face: &Face,
    other: &Body,
    other_face: &Face,
    tolerance: Tolerance,
) -> Vec<SplitCurve> {
    let mut cuts = Vec::new();
    let Some(surface) = body.surface(face.surface) else {
        return cuts;
    };
    let Some(extent) = rim_extent(body, face) else {
        return cuts;
    };
    for loop_ in &other_face.loops {
        for coedge in &loop_.coedges {
            let Some(edge) = other.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = other.curve(edge.curve) else {
                continue;
            };
            let Some(pcurve) = pcurve::curve_on(surface, curve)
                .or_else(|| sampled_pcurve(surface, curve, tolerance))
            else {
                continue;
            };
            if !pcurve::agrees(surface, curve, &pcurve, tolerance.linear) {
                continue;
            }
            if !cut_through_face(body, face, &pcurve, extent * 1e-3, tolerance) {
                continue;
            }
            push_unique_cut(
                &mut cuts,
                SplitCurve::new(curve.clone(), pcurve, curve.is_closed()),
                tolerance,
            );
        }
    }
    cuts
}

/// The parameter box a face's own rims state, for a chart read as a box.
///
/// A torus and a surface of revolution are meshed and weighed over the box their face states, not
/// over its loops, so a piece of one has to say which piece of the chart it is. Its rims are that
/// statement in the chart's own parameters. A direction the rim walks a whole turn of is the whole
/// period, and the box is stated only when every rim sample stands on one of its sides: a curved
/// trim is not a box, and claiming one would claim material the face does not have.
fn stated_box(body: &Body, face: &Face, tolerance: Tolerance) -> Option<Domain> {
    let surface = body.surface(face.surface)?;
    let mut points: Vec<Point2> = Vec::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let pcurve = coedge
                .pcurve
                .clone()
                .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge))?;
            for step in 0..=32 {
                points.push(pcurve.point_at(step as f64 / 32.0));
            }
        }
    }
    if points.len() < 3 {
        return None;
    }
    let low = points
        .iter()
        .fold(Point2::new(f64::MAX, f64::MAX), |low, p| {
            Point2::new(low.x.min(p.x), low.y.min(p.y))
        });
    let high = points
        .iter()
        .fold(Point2::new(f64::MIN, f64::MIN), |high, p| {
            Point2::new(high.x.max(p.x), high.y.max(p.y))
        });
    let (period_u, period_v) = crate::surface_eval::SurfaceEval::period(surface);
    let span = |low: f64, high: f64, period: Option<f64>| -> Option<(f64, f64)> {
        match period {
            Some(period) if (high - low - period).abs() <= period * 0.25 => {
                Some((low, low + period))
            }
            _ if high > low => Some((low, high)),
            _ => None,
        }
    };
    let (u0, u1) = span(low.x, high.x, period_u)?;
    let (v0, v1) = span(low.y, high.y, period_v)?;
    let admitted = (u1 - u0).max(v1 - v0) * 1e-3;
    let on_side = points.iter().all(|point| {
        (point.x - u0).abs() <= admitted
            || (point.x - u1).abs() <= admitted
            || (point.y - v0).abs() <= admitted
            || (point.y - v1).abs() <= admitted
    });
    let _ = tolerance;
    on_side.then(|| Domain::new(u0, u1, v0, v1))
}

/// Whether a cut's parameter image divides a face, rather than running along its rim or outside it.
///
/// The test is the face itself: the region must lie on **both** sides of the cut where the cut
/// stands. A cut that only touches the boundary has its region on one side only, and one outside
/// the region has it on neither.
fn cut_through_face(
    body: &Body,
    face: &Face,
    pcurve: &PCurve,
    step: f64,
    tolerance: Tolerance,
) -> bool {
    // A face whose chart is read as a box — a torus, a surface of revolution, a whole patch — has
    // no rim to be inside of: its region is the box it states, and the loops are the seam it closes
    // through. Every other face is its trim, and the box only says how far the chart reaches.
    let inside = |point: Point2| {
        crate::classify::point_in_face_uv(body, face, (point.x, point.y), tolerance)
            || face.domain.is_some_and(|domain| {
                let admitted = (domain.u1 - domain.u0).max(domain.v1 - domain.v0) * 1e-6;
                (domain.u0 - admitted..=domain.u1 + admitted).contains(&point.x)
                    && (domain.v0 - admitted..=domain.v1 + admitted).contains(&point.y)
            })
    };
    // Anywhere along it is enough: a cut that crosses one piece of a chart crosses the whole chart,
    // and the piece it was handed is only the part of it this face states.
    for sample in 1..32 {
        let at = sample as f64 / 32.0;
        let point = pcurve.point_at(at);
        let ahead = pcurve.point_at((at + 0.01_f64).min(1.0));
        let (dx, dy) = (ahead.x - point.x, ahead.y - point.y);
        let length = dx.hypot(dy);
        if length <= f64::MIN_POSITIVE {
            continue;
        }
        let normal = Point2::new(-dy / length * step, dx / length * step);
        if inside(Point2::new(point.x + normal.x, point.y + normal.y))
            && inside(Point2::new(point.x - normal.x, point.y - normal.y))
        {
            return true;
        }
    }
    false
}

/// The diagonal of the box a face's own rim statements span in its parameters.
fn rim_extent(body: &Body, face: &Face) -> Option<f64> {
    let (mut low, mut high) = (
        Point2::new(f64::MAX, f64::MAX),
        Point2::new(f64::MIN, f64::MIN),
    );
    let mut found = false;
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let Some(pcurve) = coedge
                .pcurve
                .clone()
                .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge))
            else {
                continue;
            };
            for step in 0..=8 {
                let point = pcurve.point_at(step as f64 / 8.0);
                low = Point2::new(low.x.min(point.x), low.y.min(point.y));
                high = Point2::new(high.x.max(point.x), high.y.max(point.y));
                found = true;
            }
        }
    }
    found.then(|| (high.x - low.x).hypot(high.y - low.y))
}

/// Whether two curves are one run, in the same direction or the opposite one.
fn curve_direction(a: &CurveDef, b: &CurveDef, tolerance: Tolerance) -> Option<bool> {
    let scale = a
        .point_at(0.0)
        .distance(Point3::new(0.0, 0.0, 0.0))
        .max(b.point_at(0.0).distance(Point3::new(0.0, 0.0, 0.0)))
        .max(1.0);
    let admitted = (tolerance.linear * 10.0).max(scale * 1e-9);
    let forward = (0..=8).all(|step| {
        let t = step as f64 / 8.0;
        a.point_at(t).distance(b.point_at(t)) <= admitted
    });
    if forward {
        return Some(true);
    }
    let reversed = (0..=8).all(|step| {
        let t = step as f64 / 8.0;
        a.point_at(t).distance(b.point_at(1.0 - t)) <= admitted
    });
    reversed.then_some(false)
}

fn curve_contained_in(inner: &CurveDef, outer: &CurveDef, tolerance: Tolerance) -> bool {
    let scale = inner
        .point_at(0.0)
        .distance(Point3::new(0.0, 0.0, 0.0))
        .max(outer.point_at(0.0).distance(Point3::new(0.0, 0.0, 0.0)))
        .max(1.0);
    let admitted = (tolerance.linear * 10.0).max(scale * 1e-9);
    curve_along(inner, outer, admitted)
}

fn push_unique_cut(cuts: &mut Vec<SplitCurve>, candidate: SplitCurve, tolerance: Tolerance) {
    for stated in cuts.iter_mut() {
        if curve_direction(&stated.curve_3d, &candidate.curve_3d, tolerance).is_some() {
            if !stated.closed && candidate.closed {
                *stated = candidate;
            }
            return;
        }
        if curve_contained_in(&candidate.curve_3d, &stated.curve_3d, tolerance) {
            return;
        }
        if curve_contained_in(&stated.curve_3d, &candidate.curve_3d, tolerance) {
            *stated = candidate;
            return;
        }
    }
    cuts.push(candidate);
}

// ---------------------------------------------------------------------------------------------
// Cells
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct CellData {
    surface: SurfaceDef,
    sense: Sense,
    loops: Vec<CellLoop>,
    probe: Option<Point3>,
    /// The parameter box the cell is the whole of, when its chart is read as a box.
    ///
    /// A torus and a surface of revolution are meshed**and** integrated over the box their face
    /// states, not over the loops, so a cell of one has to say which piece of the chart it is.
    domain: Option<Domain>,
    tolerance: Tolerance,
    origins: BTreeSet<(Side, EntityId)>,
}

#[derive(Debug, Clone)]
struct CellLoop {
    internal: bool,
    coedges: Vec<CellCoedge>,
}

#[derive(Debug, Clone)]
struct CellCoedge {
    curve: CurveDef,
    /// The edge's own endpoints, in the curve's direction.
    from: Point3,
    to: Point3,
    pcurve: Option<PCurve>,
    sense: Sense,
}

fn cell_of(
    side: Side,
    origin: EntityId,
    body: &Body,
    face: &Face,
    probe: Option<Point3>,
) -> CellData {
    let surface = body
        .surface(face.surface)
        .cloned()
        .unwrap_or(SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
        });
    let mut loops = Vec::new();
    for loop_ in &face.loops {
        let mut coedges = Vec::new();
        for coedge in &loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            let (Some(one), Some(two)) =
                (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
            else {
                continue;
            };
            coedges.push(CellCoedge {
                curve: curve.clone(),
                from: one.point,
                to: two.point,
                pcurve: coedge
                    .pcurve
                    .clone()
                    .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge)),
                sense: coedge.sense,
            });
        }
        if !coedges.is_empty() {
            loops.push(CellLoop {
                internal: loop_.internal,
                coedges,
            });
        }
    }
    CellData {
        surface,
        sense: face.sense,
        loops,
        probe,
        domain: face.domain,
        tolerance: face.tolerance,
        origins: BTreeSet::from([(side, origin)]),
    }
}

/// A cylindrical or conical wall cut by level circles, stated directly as the bands between them.
///
/// A wall's own chart is a rectangle with a doubled seam, and a single closed cut across it is the
/// case the parameter-plane splitter leaves whole. The cut itself already states its height, so the
/// bands are the levels it names, each bounded by one rim at its top and one at its bottom.
fn split_band_levels(
    body: &Body,
    face: &Face,
    cuts: &[SplitCurve],
    tolerance: Tolerance,
) -> Result<Option<(Body, Vec<EntityId>)>, KernelError> {
    let Some(surface) = body.surface(face.surface) else {
        return Ok(None);
    };
    let axis = match surface {
        SurfaceDef::Cylinder { axis, .. } => axis.normalized(),
        SurfaceDef::Cone { axis, .. } => axis.normalized(),
        _ => None,
    };
    let Some(axis) = axis else {
        return Ok(None);
    };
    let Some(domain) = face.domain else {
        return Ok(None);
    };
    struct LevelCoverage {
        v: f64,
        closed: bool,
        spans: Vec<(f64, f64)>,
    }
    let mut coverage: Vec<LevelCoverage> = Vec::new();
    let mut push_level = |v: f64, closed: bool, span_pair: Option<(f64, f64)>| {
        if let Some(entry) = coverage
            .iter_mut()
            .find(|entry| (entry.v - v).abs() <= 1e-6)
        {
            entry.closed |= closed;
            if let Some(span) = span_pair {
                entry.spans.push(span);
            }
        } else {
            coverage.push(LevelCoverage {
                v,
                closed,
                spans: span_pair.into_iter().collect(),
            });
        }
    };

    for cut in cuts {
        let p_start = cut.pcurve.point_at(0.0);
        let p_end = cut.pcurve.point_at(1.0);
        if (p_start.x - p_end.x).abs() <= 1e-6
            && ((p_start.x - domain.u0)
                .rem_euclid(std::f64::consts::TAU)
                .abs()
                <= 1e-4
                || (p_start.x - domain.u1)
                    .rem_euclid(std::f64::consts::TAU)
                    .abs()
                    <= 1e-4)
        {
            continue;
        }
        let is_closed = cut.closed
            || cut
                .curve_3d
                .point_at(0.0)
                .distance(cut.curve_3d.point_at(1.0))
                <= (tolerance.linear * 100.0).max(1e-6);
        let mut stated: Option<f64> = None;
        for step in 0..=4 {
            let point = cut.pcurve.point_at(step as f64 / 4.0);
            match stated {
                Some(v) if (v - point.y).abs() > (tolerance.linear * 100.0).max(1e-6) => {
                    return Ok(None);
                }
                _ => stated = Some(point.y),
            }
        }
        let Some(v) = stated else { return Ok(None) };
        if v <= domain.v0 + tolerance.linear || v >= domain.v1 - tolerance.linear {
            continue;
        }
        if is_closed {
            push_level(v, true, None);
        } else {
            let u0 = p_start.x.min(p_end.x);
            let u1 = p_start.x.max(p_end.x);
            let span = (u1 - u0).abs();
            if span >= std::f64::consts::TAU - 1e-4 {
                push_level(v, true, None);
            } else if span > 1e-6 {
                let a = u0.rem_euclid(std::f64::consts::TAU);
                let b = a + span;
                if b <= std::f64::consts::TAU {
                    push_level(v, false, Some((a, b)));
                } else {
                    push_level(v, false, Some((a, std::f64::consts::TAU)));
                    push_level(v, false, Some((0.0, b - std::f64::consts::TAU)));
                }
            }
        }
    }
    let mut levels: Vec<f64> = Vec::new();
    for mut entry in coverage {
        if !entry.closed {
            if entry.spans.is_empty() {
                return Ok(None);
            }
            entry.spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut merged: Vec<(f64, f64)> = Vec::new();
            for (s, e) in entry.spans {
                if let Some(last) = merged.last_mut()
                    && s <= last.1 + 1e-3
                {
                    last.1 = last.1.max(e);
                } else {
                    merged.push((s, e));
                }
            }
            let covered: f64 = merged.iter().map(|(s, e)| e - s).sum();
            if covered < std::f64::consts::TAU - 1e-3 {
                return Ok(None);
            }
        }
        levels.push(entry.v);
    }
    if levels.is_empty() {
        return Ok(None);
    }
    levels.sort_by(|one, other| one.total_cmp(other));
    let mut bounds = vec![domain.v0];
    bounds.extend(levels);
    bounds.push(domain.v1);
    let mut builder = Builder::new();
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut faces = Vec::new();
    let mut ids = Vec::new();
    let mut rims: Vec<(f64, EntityId, PCurve)> = Vec::new();
    for v in bounds.iter().copied() {
        let Some(circle) = level_circle(surface, v) else {
            return Ok(None);
        };
        let Some(pcurve) = sampled_pcurve(surface, &circle, tolerance) else {
            return Ok(None);
        };
        let point = circle.point_at(0.0);
        let vertex = builder.id();
        vertices.push(Vertex {
            id: vertex,
            point,
            tolerance,
        });
        let index = curves.len();
        curves.push(circle);
        let edge = builder.id();
        edges.push(Edge {
            id: edge,
            curve: CurveRef(index),
            vertices: [vertex, vertex],
            tolerance,
        });
        rims.push((v, edge, pcurve));
    }
    let rim_of = |v: f64| -> Option<(EntityId, PCurve)> {
        rims.iter()
            .find(|(level, _, _)| (*level - v).abs() <= 1e-12)
            .map(|(_, edge, pcurve)| (*edge, pcurve.clone()))
    };
    for pair in bounds.windows(2) {
        let (low, high) = (pair[0], pair[1]);
        if high - low <= tolerance.linear {
            continue;
        }
        let (Some((low_edge, low_pcurve)), Some((high_edge, high_pcurve))) =
            (rim_of(low), rim_of(high))
        else {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Union),
                "a wall's rim does not state a circle this build can write".to_owned(),
            ));
        };
        let id = builder.id();
        ids.push(id);
        faces.push(Face {
            id,
            surface: SurfaceRef(0),
            sense: face.sense,
            loops: vec![
                Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        pcurve: Some(high_pcurve),
                        edge: high_edge,
                        sense: Sense::Forward,
                    }],
                },
                Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        pcurve: Some(low_pcurve),
                        edge: low_edge,
                        sense: Sense::Reversed,
                    }],
                },
            ],
            domain: Some(Domain::new(domain.u0, domain.u1, low, high)),
            tolerance: face.tolerance,
        });
    }
    if faces.is_empty() {
        return Ok(None);
    }
    let _ = axis;
    let mut body = Body {
        kind: BodyKind::Sheet,
        id: builder.id(),
        tolerance,
        sweep: None,
        shells: vec![Shell { faces }],
        edges,
        vertices,
        surfaces: vec![surface.clone()],
        curves,
    };
    pcurve::fill_pcurves(&mut body);
    Ok(Some((body, ids)))
}

/// The circle a wall runs at one height.
fn level_circle(surface: &SurfaceDef, v: f64) -> Option<CurveDef> {
    let (centre, radius, normal) = match surface {
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let axis = axis.normalized()?;
            (*origin + axis * v, *radius, axis)
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let axis = axis.normalized()?;
            (*apex + axis * v, (*slope * v).abs(), axis)
        }
        _ => return None,
    };
    let point = canonical_circle_point(centre, normal, radius)?;
    Some(CurveDef::Circle {
        centre,
        normal,
        radius,
        start: CurveDef::angle_of(centre, normal, point),
        span: std::f64::consts::TAU,
    })
}

/// A split cylindrical or conical wall stated as the bands it is.
///
/// The splitter's chart keeps the wall's seam edges, which are chart artefacts: the wall itself is
/// bounded by one rim at each end. Restating each full rim as one closed circle gives the band the
/// two rings its mesher and its mass term ask for, and makes the rim the same single edge the face
/// across the cut states.
fn rewrite_band_sheet(sheet: &mut Body, tolerance: Tolerance) {
    // Only an uncut wall — every rim a circle or the two axial seams — may be restated as two
    // rings. A face carrying a solved intersection arc (or a seam curve) keeps the splitter's
    // own loops: rewriting it would throw its trims away and put the whole wall back.
    let cut = sheet.shells[0].faces.iter().any(|face| {
        face.loops
            .iter()
            .flat_map(|loop_| &loop_.coedges)
            .any(|coedge| {
                sheet
                    .edge(coedge.edge)
                    .and_then(|edge| sheet.curve(edge.curve))
                    .is_some_and(|curve| {
                        matches!(curve, CurveDef::Nurbs(_) | CurveDef::CylinderSeam { .. })
                    })
            })
    });
    if cut {
        return;
    }
    let Some(surface) = sheet.surfaces.first().cloned() else {
        return;
    };
    let axis = match &surface {
        SurfaceDef::Cylinder { axis, .. } => axis.normalized(),
        SurfaceDef::Cone { axis, .. } => axis.normalized(),
        _ => None,
    };
    let Some(axis) = axis else {
        return;
    };
    let highest = sheet
        .vertices
        .iter()
        .map(|vertex| vertex.id.value())
        .chain(sheet.edges.iter().map(|edge| edge.id.value()))
        .chain(
            sheet
                .shells
                .iter()
                .flat_map(|shell| shell.faces.iter())
                .map(|face| face.id.value()),
        )
        .max()
        .unwrap_or(0);
    let mut builder = Builder::starting_at(highest + 1);
    for face_index in 0..sheet.shells[0].faces.len() {
        let face = sheet.shells[0].faces[face_index].clone();
        let mut groups: Vec<(f64, Vec<&Coedge>, f64, f64)> = Vec::new();
        let mut whole = true;
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                let Some(edge) = sheet.edge(coedge.edge) else {
                    whole = false;
                    break;
                };
                let Some(CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    ..
                }) = sheet.curve(edge.curve).cloned()
                else {
                    // A seam or spline on the wall: not a rim of the band.
                    continue;
                };
                let along = Vector3::from(centre).dot(axis);
                let span = match sheet.curve(edge.curve) {
                    Some(CurveDef::Circle { span, .. }) => span.abs(),
                    _ => 0.0,
                };
                match groups
                    .iter_mut()
                    .find(|(height, _, _, _)| (*height - along).abs() <= 1e-9)
                {
                    Some((_, arcs, total, _)) => {
                        arcs.push(coedge);
                        *total += span;
                    }
                    None => groups.push((along, vec![coedge], span, radius)),
                }
                let _ = normal;
            }
        }
        if groups.len() != 2
            || !whole
            || groups
                .iter()
                .any(|(_, _, total, _)| (total - std::f64::consts::TAU).abs() > 1e-6)
        {
            continue;
        }
        let mut loops = Vec::new();
        for (_, arcs, _, radius) in &groups {
            // The rim the arcs make: one circle, stated from the same point both faces use.
            let Some(first) = arcs.first() else {
                continue;
            };
            let Some(edge) = sheet.edge(first.edge) else {
                continue;
            };
            let Some(CurveDef::Circle { centre, normal, .. }) = sheet.curve(edge.curve).cloned()
            else {
                continue;
            };
            let _ = radius;
            let Some(point) = canonical_circle_point(centre, normal, *radius) else {
                continue;
            };
            let circle = CurveDef::Circle {
                centre,
                normal,
                radius: *radius,
                start: CurveDef::angle_of(centre, normal, point),
                span: std::f64::consts::TAU,
            };
            let Some(pcurve) = sampled_pcurve(&surface, &circle, tolerance) else {
                continue;
            };
            let vertex = builder.id();
            sheet.vertices.push(Vertex {
                id: vertex,
                point,
                tolerance,
            });
            let curve_index = sheet.curves.len();
            sheet.curves.push(circle);
            let edge = builder.id();
            sheet.edges.push(Edge {
                id: edge,
                curve: CurveRef(curve_index),
                vertices: [vertex, vertex],
                tolerance,
            });
            loops.push(Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: Some(pcurve),
                    edge,
                    sense: Sense::Forward,
                }],
            });
        }
        if loops.len() == 2 {
            sheet.shells[0].faces[face_index].loops = loops;
        }
    }
    sheet.vertices.sort_by_key(|vertex| vertex.id.value());
    sheet.edges.sort_by_key(|edge| edge.id.value());
}

/// The cut as the circle it lies on, when it lies on one.
///
/// A sphere–sphere or plane–cylinder crossing is an exact circle, and the march states it as a fitted
/// spline. Stating the circle itself is not a cosmetic change: a cap bounded by circular arcs is a
/// cap the mass properties answer in closed form, while the same cap bounded by a spline is a patch
/// they can only sample.
fn exact_cut(
    body: &Body,
    face: &Face,
    cut: &SplitCurve,
    tolerance: Tolerance,
) -> Option<SplitCurve> {
    let surface = body.surface(face.surface)?;
    if matches!(surface, SurfaceDef::Nurbs(_)) {
        return None;
    }
    let analytical_or_sampled = |curve: &CurveDef| {
        pcurve::curve_on(surface, curve)
            .filter(|pc| pcurve::agrees(surface, curve, pc, tolerance.linear))
            .or_else(|| sampled_pcurve(surface, curve, tolerance))
    };
    // A cut that is one circle is restated as that circle, so the faces either side of it share an
    // exact arc rather than two samplings of it.
    if let Some(curve) = circle_restatement(cut, tolerance) {
        let closed = cut.closed
            || matches!(
                curve,
                CurveDef::Circle { span, .. }
                    if (span.abs() - std::f64::consts::TAU).abs() <= 1e-6
            );
        let pcurve = analytical_or_sampled(&curve)?;
        return Some(SplitCurve::new(curve, pcurve, closed));
    }
    // A cut that is not one circle is restated on **this** face's chart: a cut stated against the
    // surface across it is a curve and a pcurve that do not agree here, and this is where the face's
    // own statement of it is made.
    let pcurve = analytical_or_sampled(&cut.curve_3d)?;
    Some(SplitCurve::new(cut.curve_3d.clone(), pcurve, cut.closed))
}

/// The cut restated as the one circle it lies on, when it does.
fn circle_restatement(cut: &SplitCurve, tolerance: Tolerance) -> Option<CurveDef> {
    if matches!(cut.curve_3d, CurveDef::Circle { .. }) {
        return Some(cut.curve_3d.clone());
    }
    const STEPS: usize = 24;
    let samples: Vec<Point3> = (0..=STEPS)
        .map(|step| cut.curve_3d.point_at(step as f64 / STEPS as f64))
        .collect();
    let (centre, normal, radius) =
        circumcircle(samples[0], samples[STEPS / 3], samples[2 * STEPS / 3])?;
    // Three points that are nearly in line name a circle of absurd radius, and a check admitted to
    // `radius * 1e-6` then admits everything. A cut is a circle only when the circle is the size of
    // the cut: one much wider than the samples' own extent is a straight line wearing a centre.
    let extent = samples
        .iter()
        .map(|point| point.distance(samples[0]))
        .fold(0.0_f64, f64::max)
        .max(samples[0].distance(samples[STEPS]));
    if extent <= tolerance.linear || radius > extent * 1e3 {
        return None;
    }
    let admitted = (tolerance.linear * 100.0).max(extent * 1e-6);
    if !samples
        .iter()
        .all(|point| on_circle(*point, centre, normal, radius, admitted))
    {
        return None;
    }
    let start = CurveDef::angle_of(centre, normal, samples[0]);
    let mut total = 0.0;
    let mut previous = start;
    for point in &samples[1..] {
        let angle = CurveDef::angle_of(centre, normal, *point);
        let mut delta = angle - previous;
        while delta > std::f64::consts::PI {
            delta -= std::f64::consts::TAU;
        }
        while delta < -std::f64::consts::PI {
            delta += std::f64::consts::TAU;
        }
        total += delta;
        previous = angle;
    }
    // The flag says the cut closes, and the samples say how far it actually runs: a crossing
    // clipped to one face of a periodic surface is a piece of the circle it lies on, not the whole
    // of it, and filling in the rest would cut material the face does not have.
    let closes_3d = samples[0].distance(samples[STEPS]) <= admitted;
    let span = if (cut.closed || closes_3d) && (total.abs() - std::f64::consts::TAU).abs() <= 0.1 {
        total.signum() * std::f64::consts::TAU
    } else {
        total
    };
    // A cut shorter than the body's own tolerance cuts nothing, whatever arc it stands on.
    if !span.is_finite() || radius * span.abs() <= tolerance.linear {
        return None;
    }
    Some(CurveDef::Circle {
        centre,
        normal,
        radius,
        start,
        span,
    })
}

/// The parameter-plane image of a curve, sampled where it agrees and stated as a degree-1 spline.
///
/// A sampled pcurve is judged at its own vertices (docs/adr/0037), and each vertex here is the exact
/// parameter of a point on the surface, so the statement is exact rather than a fit. A chart whose
/// evaluator wraps is unwrapped along the run, which is what that chart reads; a clamped patch
/// states each vertex inside its box, so its run jumps where the rim crosses the seam.
fn sampled_pcurve(surface: &SurfaceDef, curve: &CurveDef, tolerance: Tolerance) -> Option<PCurve> {
    const STEPS: usize = 32;
    let period = surface_period_u(surface, tolerance);
    // A chart the evaluator wraps reads a run past its own end; a clamped patch reads the end as
    // the boundary row, so its run stays inside the box and jumps at the seam. Which of the two
    // this is, is the evaluator's own statement of its period, not the geometry's closure.
    let wraps = crate::surface_eval::SurfaceEval::period(surface)
        .0
        .is_some();
    let mut control: Vec<Point2> = Vec::with_capacity(STEPS + 1);
    let mut previous: Option<f64> = None;
    for step in 0..=STEPS {
        let point = curve.point_at(step as f64 / STEPS as f64);
        let (u, v) = match pcurve::parameters(surface, point) {
            Some(parameters) => parameters,
            None => surface.invert(point, None, (tolerance.linear * 0.1).max(1e-12))?,
        };
        let u = match (period, previous) {
            (Some(period), Some(previous)) if wraps => {
                let mut u = u;
                while u - previous > period * 0.5 {
                    u -= period;
                }
                while previous - u > period * 0.5 {
                    u += period;
                }
                u
            }
            _ => u,
        };
        previous = Some(u);
        control.push(Point2::new(u, v));
    }
    let mut knots = vec![0.0, 0.0];
    for step in 1..STEPS {
        knots.push(step as f64 / STEPS as f64);
    }
    knots.extend([1.0, 1.0]);
    cadio_model::NurbsCurve2::new(1, control, vec![1.0; STEPS + 1], knots)
        .ok()
        .map(PCurve::Nurbs2)
}

/// Restate every free-form cell the right way up.
///
/// A clamped patch's own frame is not always the material's outward side: a ball's down hemisphere is
/// written with its meridian running downward, so its face says `Reversed` while the geometry is the
/// same sphere. Reparameterising that patch as `v → v0 + v1 − v` states the same points with the
/// frame on the material's side, and the face then says `Forward` like every other. Nothing about
/// the body changes; what changes is that no reader has to carry a second sign for it.
fn upright_frames(cells: Vec<CellData>) -> Vec<CellData> {
    cells
        .into_iter()
        .map(|cell| {
            if cell.sense != Sense::Reversed {
                return cell;
            }
            let SurfaceDef::Nurbs(patch) = &cell.surface else {
                return cell;
            };
            let ([_, _], [v0, v1]) = patch.domain();
            let mut control: Vec<Vec<Point3>> = patch.control.clone();
            let mut weights: Vec<Vec<f64>> = patch.weights.clone();
            for row in &mut control {
                row.reverse();
            }
            for row in &mut weights {
                row.reverse();
            }
            let knots_v: Vec<f64> = patch
                .knots_v
                .iter()
                .rev()
                .map(|knot| v0 + v1 - knot)
                .collect();
            let Some(flipped) = cadio_model::nurbs::NurbsSurface::new(
                patch.degree_u,
                patch.degree_v,
                control,
                weights,
                patch.knots_u.clone(),
                knots_v,
            )
            .ok() else {
                return cell;
            };
            // Every rim is restated the same way the patch was.
            let mut turned = Vec::with_capacity(cell.loops.len());
            for loop_ in &cell.loops {
                let mut coedges = Vec::with_capacity(loop_.coedges.len());
                for coedge in &loop_.coedges {
                    let pcurve = match coedge.pcurve.as_ref() {
                        Some(stated) => match pcurve_flipped_v(stated, v0, v1) {
                            Some(flipped) => Some(flipped),
                            None => return cell,
                        },
                        None => None,
                    };
                    coedges.push(CellCoedge {
                        curve: coedge.curve.clone(),
                        from: coedge.from,
                        to: coedge.to,
                        pcurve,
                        sense: coedge.sense,
                    });
                }
                turned.push(CellLoop {
                    internal: loop_.internal,
                    coedges,
                });
            }
            CellData {
                surface: SurfaceDef::Nurbs(Box::new(flipped)),
                sense: Sense::Forward,
                loops: turned,
                probe: cell.probe,
                domain: cell.domain,
                tolerance: cell.tolerance,
                origins: cell.origins,
            }
        })
        .collect()
}

/// The same pcurve with its `v` read the other way: `v → v0 + v1 − v`.
fn pcurve_flipped_v(pcurve: &PCurve, v0: f64, v1: f64) -> Option<PCurve> {
    let flip = |point: Point2| Point2::new(point.x, v0 + v1 - point.y);
    match pcurve {
        PCurve::Line2 { from, to } => Some(PCurve::Line2 {
            from: flip(*from),
            to: flip(*to),
        }),
        PCurve::Nurbs2(spline) => Some(PCurve::Nurbs2(cadio_model::NurbsCurve2 {
            degree: spline.degree,
            control: spline.control.iter().map(|point| flip(*point)).collect(),
            weights: spline.weights.clone(),
            knots: spline.knots.clone(),
        })),
        // A circle or an ellipse in the parameters would have to be re-swept rather than reflected,
        // and a clamped patch states neither: the image of a rim on it is a run of samples.
        PCurve::Circle2 { .. } | PCurve::Ellipse2 { .. } => None,
    }
}

/// Join cells that lie on one surface and share one rim.
///
/// Two hemispheres of one sphere kept by a boolean are one cap, and stating them as one face is what
/// lets the cap's boundary be the ring it is: a mass property, a tessellator and a reader all see the
/// cap rather than two pieces of it.
fn merge_cells(mut cells: Vec<CellData>, tolerance: Tolerance) -> Vec<CellData> {
    loop {
        let mut found: Option<(usize, usize, usize, usize)> = None;
        'scan: for one in 0..cells.len() {
            for other in one + 1..cells.len() {
                if cells[one].surface != cells[other].surface
                    || cells[one].sense != cells[other].sense
                    || cells[one].loops.len() != 1
                    || cells[other].loops.len() != 1
                    // A cell that states the box it is the whole of cannot become part of a
                    // larger one: the merged region is not a box, and the chart reads the box.
                    || cells[one].domain.is_some()
                    || cells[other].domain.is_some()
                {
                    continue;
                }
                let mut shared = Vec::new();
                for (a, first) in cells[one].loops[0].coedges.iter().enumerate() {
                    for (b, second) in cells[other].loops[0].coedges.iter().enumerate() {
                        if same_coedge(first, second, tolerance) {
                            shared.push((a, b));
                        }
                    }
                }
                if shared.len() == 1 {
                    found = Some((one, other, shared[0].0, shared[0].1));
                    break 'scan;
                }
            }
        }
        let Some((one, other, at_one, at_other)) = found else {
            break;
        };
        let first = cells[one].loops[0].coedges.clone();
        let second = cells[other].loops[0].coedges.clone();
        let mut joined = Vec::with_capacity(first.len() + second.len() - 2);
        let count = second.len();
        for step in 1..count {
            joined.push(second[(at_other + step) % count].clone());
        }
        let count = first.len();
        for step in 1..count {
            joined.push(first[(at_one + step) % count].clone());
        }
        cells[one].loops[0].coedges = joined;
        let merged_origins = cells[other].origins.clone();
        cells[one].origins.extend(merged_origins);
        cells.remove(other);
    }
    cells
}

/// Split a spherical cell that covers the **far** side of its ring into a belt and a near cap.
///
/// The closed form's cap term names the near side of a ring. The far side is the same sphere with
/// the other winding, and it is a belt from the ring to the ring's mirror through the sphere's
/// centre plus the cap beyond that mirror. Both are regions the mass properties state in closed
/// form, and the two rims are the same circle walked from the same point, so the belt's own vertex
/// distance is exactly the axial span its term asks for.
fn split_far_caps(cells: Vec<CellData>, tolerance: Tolerance) -> Vec<CellData> {
    let mut out = Vec::with_capacity(cells.len());
    for cell in cells {
        let SurfaceDef::Sphere { centre, radius } = cell.surface.clone() else {
            out.push(cell);
            continue;
        };
        let _ = radius;
        if cell.loops.len() != 1 || cell.loops[0].coedges.is_empty() {
            out.push(cell);
            continue;
        }
        let Some(CurveDef::Circle {
            centre: ring_centre,
            radius: ring_radius,
            ..
        }) = Some(cell.loops[0].coedges[0].curve.clone())
        else {
            out.push(cell);
            continue;
        };
        let ring = cell_ring(&cell, tolerance);
        if ring.len() < 3 {
            out.push(cell);
            continue;
        }
        let offset = Vector3::from(ring_centre) - Vector3::from(centre);
        let Some(axis) = offset.normalized() else {
            out.push(cell);
            continue;
        };
        let mut area = Vector3::new(0.0, 0.0, 0.0);
        for index in 0..ring.len() {
            let one = Vector3::from(ring[index]) - Vector3::from(centre);
            let two = Vector3::from(ring[(index + 1) % ring.len()]) - Vector3::from(centre);
            area = area + one.cross(two);
        }
        if area.dot(axis) >= 0.0 {
            out.push(cell);
            continue;
        }
        // The ring's mirror through the sphere's centre: the same radius, the opposite side.
        let axial = (Vector3::from(ring_centre) - Vector3::from(centre)).dot(axis);
        let mirror_centre = centre + axis * -axial;
        let Some(witness) = canonical_circle_point(ring_centre, axis, ring_radius) else {
            out.push(cell);
            continue;
        };
        let mirror_point =
            witness + axis * (-2.0 * (Vector3::from(witness) - Vector3::from(centre)).dot(axis));
        let outward = axis * -1.0;
        let start = CurveDef::angle_of(mirror_centre, outward, mirror_point);
        let circle = CurveDef::Circle {
            centre: mirror_centre,
            normal: outward,
            radius: ring_radius,
            start,
            span: std::f64::consts::TAU,
        };
        let Some(pcurve) = sampled_pcurve(&cell.surface, &circle, tolerance) else {
            out.push(cell);
            continue;
        };
        let mirror = CellCoedge {
            curve: circle,
            from: mirror_point,
            to: mirror_point,
            pcurve: Some(pcurve),
            sense: Sense::Forward,
        };
        let mut belt = cell.clone();
        belt.loops.push(CellLoop {
            internal: false,
            coedges: vec![CellCoedge {
                sense: Sense::Reversed,
                ..mirror.clone()
            }],
        });
        let cap = CellData {
            surface: cell.surface.clone(),
            sense: cell.sense,
            loops: vec![CellLoop {
                internal: false,
                coedges: vec![mirror],
            }],
            probe: None,
            domain: None,
            tolerance: cell.tolerance,
            origins: cell.origins.clone(),
        };
        out.push(belt);
        out.push(cap);
    }
    out
}

/// The point of a circle a whole ring is stated from: fixed by the circle's own frame, so two faces
/// on the same rim name the same vertex whatever order their loops happened to walk.
fn canonical_circle_point(centre: Point3, axis: Vector3, radius: f64) -> Option<Point3> {
    let axis = axis.normalized()?;
    let reference = if axis.dot(Vector3::new(0.0, 1.0, 0.0)).abs() < 0.9 {
        Vector3::new(0.0, 1.0, 0.0)
    } else {
        Vector3::new(1.0, 0.0, 0.0)
    };
    let across = (reference - axis * reference.dot(axis)).normalized()?;
    Some(centre + across * radius)
}

/// One cell's outer boundary as a ring of points, in the direction its coedges walk it.
fn cell_ring(cell: &CellData, tolerance: Tolerance) -> Vec<Point3> {
    let mut points = Vec::new();
    let Some(loop_) = cell.loops.first() else {
        return points;
    };
    for coedge in &loop_.coedges {
        const STEPS: usize = 16;
        let parameters: Vec<f64> = if coedge.sense == Sense::Forward {
            (0..=STEPS).map(|step| step as f64 / STEPS as f64).collect()
        } else {
            (0..=STEPS)
                .rev()
                .map(|step| step as f64 / STEPS as f64)
                .collect()
        };
        for t in parameters {
            let point = coedge.curve.point_at(t);
            if points
                .last()
                .is_none_or(|last: &Point3| last.distance(point) > tolerance.linear)
            {
                points.push(point);
            }
        }
    }
    points
}

/// Whether two cells' coedges are the same rim: the same run of the same curve.
fn same_coedge(one: &CellCoedge, other: &CellCoedge, tolerance: Tolerance) -> bool {
    let near = |a: Point3, b: Point3| a.distance(b) <= (tolerance.linear * 100.0).max(1e-9);
    let ends = (near(one.from, other.from) && near(one.to, other.to))
        || (near(one.from, other.to) && near(one.to, other.from));
    ends && curve_direction(&one.curve, &other.curve, tolerance).is_some()
}

/// A dome cell's interior point: the middle of its cut and its rim, in the face's parameters.
///
/// A dome is split into exactly the cells one open cut makes, and each cell is bounded by that cut
/// and one rim arc. The two boundary midpoints are on opposite edges of the cell, so their midpoint
/// in the parameter plane is inside it, and it is on the material's side by construction.
fn dome_cell_probe(body: &Body, face: EntityId, tolerance: Tolerance) -> Option<Point3> {
    let face = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|candidate| candidate.id == face)?
        .clone();
    let surface = body.surface(face.surface)?.clone();
    if face.loops.len() == 1 && face.loops[0].coedges.len() == 2 {
        let period = surface_period_u(&surface, tolerance);
        let one = face.loops[0].coedges[0].pcurve.as_ref()?.point_at(0.5);
        let mut two = face.loops[0].coedges[1].pcurve.as_ref()?.point_at(0.5);
        if let Some(period) = period {
            while two.x - one.x > period * 0.5 {
                two.x -= period;
            }
            while one.x - two.x > period * 0.5 {
                two.x += period;
            }
        }
        let middle = Point2::new((one.x + two.x) * 0.5, (one.y + two.y) * 0.5);
        return Some(surface.eval(middle.x, middle.y).point);
    }
    // Polar-wrapping loops on a sphere or closed-azimuth NURBS dome enclose a pole or equatorial belt
    // whose 2D loop is open in `u`. Check before `sheet_face_probe` so a small chord deviation along
    // `v = const` is not mistaken for a closed 2D loop on the rim itself.
    let linear_tol = (tolerance.linear * 100.0).max(1e-6);
    let polar_dome = match &surface {
        SurfaceDef::Sphere { .. } => surface_period_u(&surface, tolerance).map(|period| {
            (
                period,
                0.0_f64,
                -std::f64::consts::FRAC_PI_2,
                std::f64::consts::FRAC_PI_2,
                true,
                true,
            )
        }),
        SurfaceDef::Nurbs(nurbs) => {
            let ([u0, u1], [v0, v1]) = nurbs.domain();
            let u_span = (u1 - u0).abs();
            let u_mid = 0.5 * (u0 + u1);
            let closes_u = u_span > 0.0
                && (0..=4).all(|k| {
                    let v = v0 + (v1 - v0) * (k as f64 / 4.0);
                    surface
                        .eval(u0, v)
                        .point
                        .distance(surface.eval(u1, v).point)
                        <= linear_tol
                });
            if closes_u {
                let v0_pole = surface
                    .eval(u0, v0)
                    .point
                    .distance(surface.eval(u_mid, v0).point)
                    <= linear_tol;
                let v1_pole = surface
                    .eval(u0, v1)
                    .point
                    .distance(surface.eval(u_mid, v1).point)
                    <= linear_tol;
                (v0_pole || v1_pole).then_some((u_span, u_mid, v0, v1, v0_pole, v1_pole))
            } else {
                None
            }
        }
        _ => None,
    };
    if let Some((period, u_mid, v_lo, v_hi, lo_pole, hi_pole)) = polar_dome {
        let loop_v_avg = |loop_: &Loop| -> Option<(f64, bool)> {
            let mut v_sum = 0.0;
            let mut count = 0usize;
            let mut u_first: Option<f64> = None;
            let mut u_last: Option<f64> = None;
            for coedge in &loop_.coedges {
                let pc = coedge.pcurve.as_ref()?;
                let p0 = pc.point_at(0.0);
                let p1 = pc.point_at(1.0);
                if u_first.is_none() {
                    u_first = Some(if coedge.sense == Sense::Forward {
                        p0.x
                    } else {
                        p1.x
                    });
                }
                u_last = Some(if coedge.sense == Sense::Forward {
                    p1.x
                } else {
                    p0.x
                });
                for k in 0..=8 {
                    v_sum += pc.point_at(k as f64 / 8.0).y;
                    count += 1;
                }
            }
            let wraps = match (u_first, u_last) {
                (Some(a), Some(b)) => (b - a).abs() > period * 0.5,
                _ => false,
            };
            (count > 0).then(|| (v_sum / count as f64, wraps))
        };
        if face.loops.len() == 1
            && let Some((v_avg, wraps)) = loop_v_avg(&face.loops[0])
            && wraps
        {
            let span = (v_hi - v_lo).abs().max(1e-3);
            let step = span * 1e-4;
            let v_pole = if lo_pole && hi_pole {
                if v_avg >= 0.5 * (v_lo + v_hi) {
                    v_hi - step
                } else {
                    v_lo + step
                }
            } else if hi_pole {
                v_hi - step
            } else {
                v_lo + step
            };
            return Some(surface.eval(u_mid, v_pole).point);
        }
        if face.loops.len() == 2
            && let (Some((v0, w0)), Some((v1, w1))) =
                (loop_v_avg(&face.loops[0]), loop_v_avg(&face.loops[1]))
            && (w0 || w1)
        {
            return Some(surface.eval(u_mid, 0.5 * (v0 + v1)).point);
        }
    }
    sheet_face_probe(body, face.id, tolerance)
}

/// A point inside a cell, read from its own parameter-plane boundary.
///
/// A dome's cells are bounded by open arcs and a rim arc, a loop the generic interior search reads
/// through a periodic chart and can land in the other cell. The loop's pcurves already describe the
/// region exactly in the plane, so an interior point is chosen there and lifted once.
fn sheet_face_probe(body: &Body, face: EntityId, tolerance: Tolerance) -> Option<Point3> {
    let face = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|candidate| candidate.id == face)?
        .clone();
    let surface = body.surface(face.surface)?.clone();
    let period = surface_period_u(&surface, tolerance);
    let mut polygons: Vec<Vec<Point2>> = Vec::new();
    for loop_ in &face.loops {
        let mut points = Vec::new();
        let mut previous: Option<f64> = None;
        for coedge in &loop_.coedges {
            let Some(pcurve) = coedge.pcurve.as_ref() else {
                continue;
            };
            const STEPS: usize = 16;
            let sequence: Vec<f64> = if coedge.sense == Sense::Forward {
                (0..=STEPS).map(|step| step as f64 / STEPS as f64).collect()
            } else {
                (0..=STEPS)
                    .rev()
                    .map(|step| step as f64 / STEPS as f64)
                    .collect()
            };
            for step in sequence {
                let mut point = pcurve.point_at(step);
                if let (Some(period), Some(last)) = (period, previous) {
                    while point.x - last > period * 0.5 {
                        point.x -= period;
                    }
                    while last - point.x > period * 0.5 {
                        point.x += period;
                    }
                }
                previous = Some(point.x);
                if points
                    .last()
                    .is_none_or(|last: &Point2| (last.x - point.x).hypot(last.y - point.y) > 1e-12)
                {
                    points.push(point);
                }
            }
        }
        if points.len() >= 3 {
            polygons.push(points);
        }
    }
    if polygons.is_empty() {
        return None;
    }
    let mut low = Point2::new(f64::INFINITY, f64::INFINITY);
    let mut high = Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    for polygon in &polygons {
        for point in polygon {
            low.x = low.x.min(point.x);
            low.y = low.y.min(point.y);
            high.x = high.x.max(point.x);
            high.y = high.y.max(point.y);
        }
    }
    let inside = |point: Point2| {
        let mut within = false;
        for polygon in &polygons {
            if crossing(polygon, point) {
                within = !within;
            }
        }
        within
    };
    let clearance = |point: Point2| {
        let mut best = f64::INFINITY;
        for polygon in &polygons {
            for index in 0..polygon.len() {
                let one = polygon[index];
                let two = polygon[(index + 1) % polygon.len()];
                best = best.min(segment_distance(point, one, two));
            }
        }
        best
    };
    const STEPS: usize = 21;
    let mut best: Option<(Point2, f64)> = None;
    for row in 1..STEPS {
        for column in 1..STEPS {
            let point = Point2::new(
                low.x + (high.x - low.x) * column as f64 / STEPS as f64,
                low.y + (high.y - low.y) * row as f64 / STEPS as f64,
            );
            if !inside(point) {
                continue;
            }
            let room = clearance(point);
            if best.is_none_or(|(_, stated)| room > stated) {
                best = Some((point, room));
            }
        }
    }
    let (point, _) = best?;
    Some(surface.eval(point.x, point.y).point)
}

fn crossing(polygon: &[Point2], point: Point2) -> bool {
    let mut inside = false;
    let mut previous = polygon[polygon.len() - 1];
    for current in polygon {
        if (current.y > point.y) != (previous.y > point.y) {
            let where_ = (previous.x - current.x) * (point.y - current.y)
                / (previous.y - current.y)
                + current.x;
            if point.x < where_ {
                inside = !inside;
            }
        }
        previous = *current;
    }
    inside
}

fn segment_distance(point: Point2, one: Point2, two: Point2) -> f64 {
    let along = Point2::new(two.x - one.x, two.y - one.y);
    let squared = along.x * along.x + along.y * along.y;
    let t = if squared > 0.0 {
        (((point.x - one.x) * along.x + (point.y - one.y) * along.y) / squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (point.x - (one.x + along.x * t)).hypot(point.y - (one.y + along.y * t))
}

fn survives(
    operation: BooleanOperation,
    side: Side,
    stated: Option<bool>,
    location: PointLocation,
) -> bool {
    if let Some(same_sense) = stated {
        return match operation {
            BooleanOperation::Union | BooleanOperation::Intersection => {
                if same_sense {
                    side == Side::Left
                } else {
                    false
                }
            }
            BooleanOperation::Removal => {
                if same_sense {
                    false
                } else {
                    side == Side::Left
                }
            }
        };
    }
    match (operation, side, location) {
        (BooleanOperation::Union, Side::Left, PointLocation::Outside) => true,
        (BooleanOperation::Union, Side::Right, PointLocation::Outside) => true,
        (BooleanOperation::Intersection, Side::Left, PointLocation::Inside) => true,
        (BooleanOperation::Intersection, Side::Right, PointLocation::Inside) => true,
        (BooleanOperation::Removal, Side::Left, PointLocation::Outside) => true,
        (BooleanOperation::Removal, Side::Right, PointLocation::Inside) => true,
        // A cell on the other boundary with no stated coincidence is inside it for the purpose of
        // what to add: the intersection keeps it, a union leaves the other body's copy to carry the
        // boundary, and a removal keeps the kept body's own cell.
        (BooleanOperation::Intersection, _, PointLocation::OnBoundary { .. }) => true,
        (BooleanOperation::Removal, Side::Left, PointLocation::OnBoundary { .. }) => true,
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------------
// Assembly
// ---------------------------------------------------------------------------------------------

struct SharedEdge {
    id: EntityId,
    curve: CurveDef,
    vertices: [EntityId; 2],
}

struct VertexTable {
    points: Vec<(Point3, EntityId)>,
    merge: f64,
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

struct MaterializedCoedge {
    edge: usize,
    sense: Sense,
    pcurve: Option<PCurve>,
}

fn max_entity_id(body: &Body) -> u64 {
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
        .chain(std::iter::once(body.id.value()))
        .max()
        .unwrap_or(0)
}

fn assemble_cells(
    cells: &[CellData],
    left_faces: &[EntityId],
    right_faces: &[EntityId],
    next_id: u64,
    options: FuseOptions,
    tolerance: Tolerance,
) -> Result<FuseResult, KernelError> {
    let entity = cells
        .iter()
        .map(|cell| cell.tolerance.linear)
        .fold(tolerance.linear, f64::max);
    let mut builder = Builder::starting_at(next_id.max(1)).journalled();
    let mut surfaces: Vec<SurfaceDef> = Vec::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut edges: Vec<SharedEdge> = Vec::new();
    let mut edge_senses: Vec<Option<Sense>> = Vec::new();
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

    for cell in cells {
        let mut cell = cell.clone();
        if let (Some(probe), SurfaceDef::Sphere { centre, .. }) = (cell.probe, cell.surface.clone())
            && cell.loops.len() == 1
        {
            let mut area = Vector3::new(0.0, 0.0, 0.0);
            for coedge in &cell.loops[0].coedges {
                let steps: Vec<f64> = if coedge.sense == Sense::Forward {
                    (0..=8).map(|step| step as f64 / 8.0).collect()
                } else {
                    (0..=8).rev().map(|step| step as f64 / 8.0).collect()
                };
                for window in steps.windows(2) {
                    let one = coedge.curve.point_at(window[0]);
                    let two = coedge.curve.point_at(window[1]);
                    area = area
                        + (Vector3::from(one) - Vector3::from(centre))
                            .cross(Vector3::from(two) - Vector3::from(centre));
                }
            }
            if area.dot(Vector3::from(probe) - Vector3::from(centre)) < 0.0 {
                let loop_ = &mut cell.loops[0];
                loop_.coedges.reverse();
                for coedge in &mut loop_.coedges {
                    coedge.sense = coedge.sense.flipped();
                }
            }
        }
        let cell = &cell;
        let surface = surface_index(&mut surfaces, &cell.surface);
        let mut built_loops = Vec::new();
        for loop_ in &cell.loops {
            let mut pieces = Vec::new();
            for coedge in &loop_.coedges {
                let from = vertices.id_of(coedge.from, &mut builder);
                let to = vertices.id_of(coedge.to, &mut builder);
                let pair = ordered_pair(from, to);
                let found = edges.iter().position(|edge| {
                    ordered_pair(edge.vertices[0], edge.vertices[1]) == pair
                        && edge_curve_match(&edge.curve, &coedge.curve, tolerance).is_some()
                });
                let (edge_index, same_direction) = match found {
                    Some(index) => {
                        let same = edge_curve_match(&edges[index].curve, &coedge.curve, tolerance)
                            == Some(true);
                        (index, same)
                    }
                    None => {
                        let id = builder.id();
                        curves.push(coedge.curve.clone());
                        edges.push(SharedEdge {
                            id,
                            curve: coedge.curve.clone(),
                            vertices: [from, to],
                        });
                        edge_senses.push(None);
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
                        tolerance.linear,
                    ) {
                        Some(source.clone())
                    } else {
                        let reversed = pcurve_reversed(source);
                        if crate::pcurve::agrees(
                            &cell.surface,
                            &edges[edge_index].curve,
                            &reversed,
                            tolerance.linear,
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
            tolerance: Tolerance {
                linear: entity,
                ..tolerance
            },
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
            shells.push(Shell { faces: Vec::new() });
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
            tolerance: Tolerance {
                linear: vertices.merge,
                ..tolerance
            },
        })
        .collect();
    vertices_out.sort_by_key(|vertex| vertex.id.value());
    let edges_out: Vec<Edge> = edges
        .iter()
        .map(|edge| Edge {
            id: edge.id,
            curve: CurveRef(curve_index(&mut curves, &edge.curve)),
            vertices: edge.vertices,
            tolerance: Tolerance {
                linear: entity,
                ..tolerance
            },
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
    orient_loops(&mut body);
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
    orient_caps_by_probe(&mut body, &probes);
    pcurve::fill_pcurves(&mut body);
    let micro_tol = options.micro_edge_tol.unwrap_or(tolerance.resolution);
    if micro_tol.is_finite() && micro_tol > 0.0 {
        collapse_micro_edges(&mut body, micro_tol);
    }
    normalize_tolerances(&mut body);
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

fn record_face_lineage(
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
fn collapse_micro_edges(body: &mut Body, micro_tol: f64) {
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
                    edge.tolerance.linear,
                ));
                break;
            }
        }
        let Some((edge_id, v_keep, v_drop, chord, base_edge_tol)) = candidate else {
            break;
        };
        let drop_tol = body.vertex(v_drop).map_or(0.0, |v| v.tolerance.linear);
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
                edge.tolerance.linear = (edge.tolerance.linear + chord * 1.1).max(base_edge_tol);
                max_incident_edge_tol = max_incident_edge_tol.max(edge.tolerance.linear);
            }
        }
        if let Some(keep_v) = body.vertices.iter_mut().find(|v| v.id == v_keep) {
            keep_v.tolerance.linear =
                (keep_v.tolerance.linear.max(drop_tol) + chord * 1.1).max(max_incident_edge_tol);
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

struct BuiltFace {
    surface: usize,
    sense: Sense,
    domain: Option<Domain>,
    tolerance: Tolerance,
    probe: Option<Point3>,
    loops: Vec<(bool, Vec<MaterializedCoedge>)>,
    edges: Vec<usize>,
    origins: BTreeSet<(Side, EntityId)>,
}

fn surface_index(surfaces: &mut Vec<SurfaceDef>, surface: &SurfaceDef) -> usize {
    if let Some(index) = surfaces.iter().position(|stated| stated == surface) {
        return index;
    }
    surfaces.push(surface.clone());
    surfaces.len() - 1
}

fn curve_index(curves: &mut Vec<CurveDef>, curve: &CurveDef) -> usize {
    // Every edge states its own curve, so the index is the one it was pushed at. The lookup keeps
    // this honest if two edges ever share one.
    if let Some(index) = curves.iter().position(|stated| stated == curve) {
        return index;
    }
    curves.push(curve.clone());
    curves.len() - 1
}

fn ordered_pair(one: EntityId, two: EntityId) -> (u64, u64) {
    let (one, two) = (one.value(), two.value());
    if one <= two { (one, two) } else { (two, one) }
}

/// The shell each face belongs to: faces connected by shared edges, in creation order.
fn shell_groups(faces: &[BuiltFace]) -> Vec<usize> {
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
fn collapse_circular_loops(body: &mut Body, tolerance: Tolerance) {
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
                        .filter(|pc| pcurve::agrees(surface, &circle, pc, tolerance.linear))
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
                    tolerance: Tolerance {
                        linear: tolerance.linear * 10.0,
                        ..tolerance
                    },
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
fn edge_curve_match(one: &CurveDef, other: &CurveDef, tolerance: Tolerance) -> Option<bool> {
    if let Some(same) = circle_direction(one, other, tolerance) {
        return Some(same);
    }
    let admitted = (tolerance.linear * 100.0).max(1e-6);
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
fn circle_direction(a: &CurveDef, b: &CurveDef, tolerance: Tolerance) -> Option<bool> {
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
    let close = (tolerance.linear * 100.0).max(1e-9);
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
fn chain_coedges(body: &Body, coedges: &[Coedge]) -> Vec<Coedge> {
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
fn loop_circle(body: &Body, loop_: &Loop, tolerance: Tolerance) -> Option<(Vec<Point3>, CurveDef)> {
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
                            if known.distance(*at) > tolerance.linear * 100.0
                                || (known_axis.normalized()? - axis.normalized()?).length() > 1e-9
                                || (radius - arc).abs() > tolerance.linear * 100.0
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
                .is_none_or(|last: &Point3| last.distance(point) > tolerance.linear)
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
        if fit_r <= tolerance.linear || extent <= tolerance.linear || fit_r > extent * 1e3 {
            return None;
        }
        let admitted = (tolerance.linear * 100.0).max(fit_r * 1e-6);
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
/// equations — a two-colouring of the loop graph, solved per component with the smaller number of
/// turns.
fn orient_loops(body: &mut Body) {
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
    // Choose the component's root side that turns the fewer loops round.
    let mut roots: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in 0..keys.len() {
        let (root, _) = find(&mut parent, &mut parity, index);
        roots.entry(root).or_default().push(index);
    }
    for members in roots.values() {
        let mut planar_area = 0.0;
        for &index in members {
            let (shell, face, loop_) = keys[index];
            let face_ = &body.shells[shell].faces[face];
            let loop_ref = &face_.loops[loop_];
            if loop_ref.internal || loop_ref.coedges.len() < 3 {
                continue;
            }
            let Some(SurfaceDef::Plane { normal, .. }) = body.surface(face_.surface) else {
                continue;
            };
            let outward = match face_.sense {
                Sense::Forward => *normal,
                Sense::Reversed => *normal * -1.0,
            };
            let mut pts = Vec::with_capacity(loop_ref.coedges.len());
            let mut valid = true;
            for coedge in &loop_ref.coedges {
                let Some(edge) = body.edge(coedge.edge) else {
                    valid = false;
                    break;
                };
                let vid = match coedge.sense {
                    Sense::Forward => edge.vertices[0],
                    Sense::Reversed => edge.vertices[1],
                };
                let Some(vertex) = body.vertex(vid) else {
                    valid = false;
                    break;
                };
                pts.push(vertex.point);
            }
            if !valid || pts.len() < 3 {
                continue;
            }
            let mut area = Vector3::new(0.0, 0.0, 0.0);
            for i in 0..pts.len() {
                let a = Vector3::from(pts[i]);
                let b = Vector3::from(pts[(i + 1) % pts.len()]);
                area = area + a.cross(b);
            }
            let signed = area.dot(outward);
            planar_area += if turn[index] { -signed } else { signed };
        }
        let flip_all = if planar_area.abs() > 1e-9 {
            planar_area < 0.0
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

/// Turn a sphere cap's ring round until its winding is the side its own cell occupies.
///
/// A great-circle rim does not say which hemisphere the material is on from the ring alone; the
/// cell's probe does. The ring's area vector points to the cap the mesher will build, so it has to
/// point at the probe.
fn orient_caps_by_probe(body: &mut Body, probes: &BTreeMap<EntityId, Point3>) {
    let mut flips: Vec<(usize, usize, usize)> = Vec::new();
    for (shell_index, shell) in body.shells.iter().enumerate() {
        for (face_index, face) in shell.faces.iter().enumerate() {
            let Some(probe) = probes.get(&face.id).copied() else {
                continue;
            };
            let Some(SurfaceDef::Sphere { centre, .. }) = body.surface(face.surface) else {
                continue;
            };
            if face.loops.len() != 1 || face.loops[0].coedges.is_empty() {
                continue;
            }
            let mut area = Vector3::new(0.0, 0.0, 0.0);
            for coedge in &face.loops[0].coedges {
                let Some(edge) = body.edge(coedge.edge) else {
                    continue;
                };
                let Some(curve) = body.curve(edge.curve) else {
                    continue;
                };
                let steps: Vec<f64> = if coedge.sense == Sense::Forward {
                    (0..=8).map(|step| step as f64 / 8.0).collect()
                } else {
                    (0..=8).rev().map(|step| step as f64 / 8.0).collect()
                };
                for window in steps.windows(2) {
                    let one = curve.point_at(window[0]);
                    let two = curve.point_at(window[1]);
                    area = area
                        + (Vector3::from(one) - Vector3::from(*centre))
                            .cross(Vector3::from(two) - Vector3::from(*centre));
                }
            }
            if area.dot(Vector3::from(probe) - Vector3::from(*centre)) < 0.0 {
                let edges: Vec<EntityId> = face.loops[0]
                    .coedges
                    .iter()
                    .map(|coedge| coedge.edge)
                    .collect();
                flips.push((shell_index, face_index, 0));
                // The plane that closes this rim walks it the other way; turn its hole round too
                // so the rim is still one use each way and the hole keeps subtracting its area.
                for (other_shell, shell) in body.shells.iter().enumerate() {
                    for (other_face, other) in shell.faces.iter().enumerate() {
                        if other_shell == shell_index && other_face == face_index {
                            continue;
                        }
                        for (loop_index, loop_) in other.loops.iter().enumerate() {
                            if loop_index == 0 && !loop_.internal {
                                continue;
                            }
                            if loop_
                                .coedges
                                .iter()
                                .any(|coedge| edges.contains(&coedge.edge))
                            {
                                flips.push((other_shell, other_face, loop_index));
                            }
                        }
                    }
                }
            }
        }
    }
    flips.sort_unstable();
    flips.dedup();
    for (shell, face, loop_index) in flips {
        let Some(loop_) = body.shells[shell].faces[face].loops.get_mut(loop_index) else {
            continue;
        };
        loop_.coedges.reverse();
        for coedge in &mut loop_.coedges {
            coedge.sense = coedge.sense.flipped();
        }
    }
}

/// Raise every entity's tolerance to the loosest face it belongs to.
///
/// A splitter, a merge and a rewrite each state the grading they were given; an edge that ends up
/// bounding a face graded more loosely than itself is restated at that face's tolerance, because a
/// tolerance may only ever be widened.
fn normalize_tolerances(body: &mut Body) {
    let face_max = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .map(|face| face.tolerance.linear)
        .fold(0.0_f64, f64::max);
    let edge_max = body
        .edges
        .iter()
        .map(|edge| edge.tolerance.linear)
        .fold(face_max, f64::max);
    for edge in &mut body.edges {
        if edge.tolerance.linear < edge_max {
            edge.tolerance.linear = edge_max;
        }
    }
    for vertex in &mut body.vertices {
        if vertex.tolerance.linear < edge_max {
            vertex.tolerance.linear = edge_max;
        }
    }
}

/// One coedge cut at every assembled vertex that stands on its curve.
fn split_coedge(
    coedge: CellCoedge,
    vertices: &VertexTable,
    nodes: &[(Point3, CurveDef)],
    builder: &mut Builder,
    tolerance: Tolerance,
) -> Vec<CellCoedge> {
    // A free-form rim is already cut at the crossing its own splitter found; re-cutting it by
    // sampling would move its ends off the arcs it shares with the face across it.
    if matches!(coedge.curve, CurveDef::CylinderSeam { .. }) {
        return vec![coedge];
    }
    let admit = (tolerance.linear * 100.0).max(1e-9);
    let mut inserts: Vec<(f64, Point3)> = Vec::new();
    let start = coedge.curve.point_at(0.0);
    let end = coedge.curve.point_at(1.0);
    for (point, _) in &vertices.points {
        if point.distance(start) <= admit || point.distance(end) <= admit {
            continue;
        }
        if crate::validate::distance_to_curve(&coedge.curve, *point) > admit {
            continue;
        }
        // A node splits this rim only when a stated run along this same rim ends in it.
        let rides = nodes.iter().any(|(node, curve)| {
            node.distance(*point) <= admit
                && (curve_along(curve, &coedge.curve, admit)
                    || curve_along(&coedge.curve, curve, admit))
        });
        if !rides {
            continue;
        }
        let Some(t) = nearest_parameter(&coedge.curve, *point) else {
            continue;
        };
        if !(1e-9..=1.0 - 1e-9).contains(&t) {
            continue;
        }
        if inserts
            .iter()
            .any(|(stated, _)| (*stated - t).abs() <= 1e-9)
        {
            continue;
        }
        inserts.push((t, *point));
    }
    if inserts.is_empty() {
        return vec![coedge];
    }
    inserts.sort_by(|one, other| one.0.total_cmp(&other.0));
    let mut bounds = vec![0.0];
    bounds.extend(inserts.iter().map(|(t, _)| *t));
    bounds.push(1.0);
    let mut out = Vec::with_capacity(bounds.len() - 1);
    let endpoint = |t: f64, at_end: bool| -> Point3 {
        if let Some((_, point)) = inserts
            .iter()
            .find(|(stated, _)| (*stated - t).abs() <= 1e-12)
        {
            return *point;
        }
        if at_end { coedge.to } else { coedge.from }
    };
    for pair in bounds.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        if to - from <= 1e-12 {
            continue;
        }
        let Some(curve) = curve_sub(&coedge.curve, from, to) else {
            continue;
        };
        let pcurve = coedge
            .pcurve
            .as_ref()
            .and_then(|stated| pcurve_sub(stated, from, to));
        out.push(CellCoedge {
            curve,
            from: endpoint(from, false),
            to: endpoint(to, true),
            pcurve,
            sense: coedge.sense,
        });
    }
    let _ = builder;
    if out.is_empty() {
        return vec![coedge];
    }
    // A reversed coedge walks its curve backwards, so the pieces are visited from the far end.
    if coedge.sense == Sense::Reversed {
        out.reverse();
    }
    out
}

/// Whether one stated run lies along another: its ends and middle are on the other curve.
fn curve_along(inner: &CurveDef, outer: &CurveDef, admitted: f64) -> bool {
    [0.0, 0.5, 1.0]
        .iter()
        .all(|t| crate::validate::distance_to_curve(outer, inner.point_at(*t)) <= admitted)
}

/// The parameter on `curve` nearest `point`, by a sampled seed and a golden-section refinement.
fn nearest_parameter(curve: &CurveDef, point: Point3) -> Option<f64> {
    const STEPS: usize = 64;
    let mut best = (0usize, f64::INFINITY);
    for step in 0..=STEPS {
        let t = step as f64 / STEPS as f64;
        let distance = curve.point_at(t).distance(point);
        if distance < best.1 {
            best = (step, distance);
        }
    }
    let mut low = (best.0.saturating_sub(1)) as f64 / STEPS as f64;
    let mut high = ((best.0 + 1).min(STEPS)) as f64 / STEPS as f64;
    let ratio = (5.0_f64.sqrt() - 1.0) * 0.5;
    for _ in 0..48 {
        let one = high - (high - low) * ratio;
        let two = low + (high - low) * ratio;
        if curve.point_at(one).distance(point) <= curve.point_at(two).distance(point) {
            high = two;
        } else {
            low = one;
        }
    }
    Some((low + high) * 0.5)
}

/// The part of a 3D curve between two of its own parameters.
fn curve_sub(curve: &CurveDef, from: f64, to: f64) -> Option<CurveDef> {
    match curve {
        CurveDef::Line { .. } => Some(CurveDef::line(curve.point_at(from), curve.point_at(to))),
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => Some(CurveDef::Circle {
            centre: *centre,
            normal: *normal,
            radius: *radius,
            start: start + span * from,
            span: span * (to - from),
        }),
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => Some(CurveDef::Ellipse {
            centre: *centre,
            normal: *normal,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span * from,
            span: span * (to - from),
        }),
        CurveDef::Nurbs(spline) => {
            // A split at either end is no split at all: the splitter refuses a parameter on the
            // domain's own boundary, and a piece that starts where the curve does must not ask.
            let tail = if from <= 1e-12 {
                spline.clone()
            } else {
                let [low, high] = spline.domain();
                let at = low + (high - low) * from;
                crate::nurbs_ops::split_curve(spline, at).ok()?.1
            };
            if to >= 1.0 - 1e-12 {
                return Some(CurveDef::Nurbs(tail));
            }
            let share = if from <= 1e-12 {
                to
            } else {
                (to - from) / (1.0 - from)
            };
            let [low, high] = tail.domain();
            let at = low + (high - low) * share;
            let (head, _) = crate::nurbs_ops::split_curve(&tail, at).ok()?;
            Some(CurveDef::Nurbs(head))
        }
        CurveDef::CylinderSeam {
            first_origin,
            first_axis,
            second_origin,
            second_axis,
            radius,
            branch,
            start,
            span,
        } => Some(CurveDef::CylinderSeam {
            first_origin: *first_origin,
            first_axis: *first_axis,
            second_origin: *second_origin,
            second_axis: *second_axis,
            radius: *radius,
            branch: *branch,
            start: start + span * from,
            span: span * (to - from),
        }),
    }
}

/// The part of a parameter-plane curve between two of the 3D curve's own parameters.
fn pcurve_sub(curve: &PCurve, from: f64, to: f64) -> Option<PCurve> {
    match curve {
        PCurve::Line2 { .. } => Some(PCurve::Line2 {
            from: curve.point_at(from),
            to: curve.point_at(to),
        }),
        PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => Some(PCurve::Circle2 {
            centre: *centre,
            radius: *radius,
            start: start + span * from,
            span: span * (to - from),
        }),
        PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => Some(PCurve::Ellipse2 {
            centre: *centre,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span * from,
            span: span * (to - from),
        }),
        PCurve::Nurbs2(spline) => {
            let lifted = cadio_model::NurbsCurve {
                degree: spline.degree,
                control: spline
                    .control
                    .iter()
                    .map(|point| Point3::new(point.x, point.y, 0.0))
                    .collect(),
                weights: spline.weights.clone(),
                knots: spline.knots.clone(),
            };
            let [low, high] = lifted.domain();
            let tail = if from <= 1e-12 {
                lifted.clone()
            } else {
                let at = low + (high - low) * from;
                crate::nurbs_ops::split_curve(&lifted, at).ok()?.1
            };
            let piece = if to >= 1.0 - 1e-12 {
                tail
            } else {
                let share = if from <= 1e-12 {
                    to
                } else {
                    (to - from) / (1.0 - from)
                };
                let [low, high] = tail.domain();
                let at = low + (high - low) * share;
                crate::nurbs_ops::split_curve(&tail, at).ok()?.0
            };
            Some(PCurve::Nurbs2(cadio_model::NurbsCurve2 {
                degree: piece.degree,
                control: piece
                    .control
                    .iter()
                    .map(|point| Point2::new(point.x, point.y))
                    .collect(),
                weights: piece.weights,
                knots: piece.knots,
            }))
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Pcurve reversal
// ---------------------------------------------------------------------------------------------

/// The same pcurve read the other way: what a coedge needs when its edge's curve was unified in the
/// opposite direction from the one its own face stated.
fn pcurve_reversed(pcurve: &PCurve) -> PCurve {
    match pcurve {
        PCurve::Line2 { from, to } => PCurve::Line2 {
            from: *to,
            to: *from,
        },
        PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => PCurve::Circle2 {
            centre: *centre,
            radius: *radius,
            start: start + span,
            span: -span,
        },
        PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => PCurve::Ellipse2 {
            centre: *centre,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span,
            span: -span,
        },
        PCurve::Nurbs2(spline) => {
            let total = spline.knots.first().copied().unwrap_or(0.0)
                + spline.knots.last().copied().unwrap_or(1.0);
            PCurve::Nurbs2(cadio_model::NurbsCurve2 {
                degree: spline.degree,
                control: spline.control.iter().rev().copied().collect(),
                weights: spline.weights.iter().rev().copied().collect(),
                knots: spline.knots.iter().rev().map(|knot| total - knot).collect(),
            })
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Tangent-junction cell refinement
// ---------------------------------------------------------------------------------------------

/// Refine an `OnBoundary` cell classification at a tangent junction using normal-curvature
/// comparison `kappa_n(A)` vs `kappa_n(B)`.
fn refine_tangent_boundary_cell(
    subface_body: &Body,
    subface: &Face,
    other: &Body,
    partner_id: EntityId,
    point: Point3,
    tolerance: Tolerance,
) -> Option<(PointLocation, Option<bool>)> {
    let partner_face = other
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| face.id == partner_id)?;
    let surf_a = subface_body.surface(subface.surface)?;
    let surf_b = other.surface(partner_face.surface)?;
    let max_dist = (tolerance.linear * 100.0).max(1e-6);
    let proj_a = surf_a.closest_point(point, subface.domain, tolerance.linear.max(1e-9))?;
    let proj_b = surf_b.closest_point(point, partner_face.domain, tolerance.linear.max(1e-9))?;
    if proj_a.distance > max_dist
        || proj_b.distance > max_dist
        || !crate::classify::point_in_face_uv(other, partner_face, (proj_b.u, proj_b.v), tolerance)
    {
        return None;
    }
    let sample_a = surf_a.eval(proj_a.u, proj_a.v);
    let (e1, e2) = CurveDef::basis(sample_a.normal);
    // Test principal tangent directions in T_p0; if both agree, use that classification.
    let mut vote_in = 0usize;
    let mut vote_out = 0usize;
    let mut vote_shared = 0usize;
    let mut vote_anti = 0usize;
    for dir in [e1, e2, e1 + e2, e1 - e2] {
        if let Some(class) = classify_tangent_junction(
            surf_a,
            (proj_a.u, proj_a.v),
            subface.sense,
            surf_b,
            (proj_b.u, proj_b.v),
            partner_face.sense,
            dir,
            tolerance,
        ) {
            match class {
                TangentCellClass::In => vote_in += 1,
                TangentCellClass::Out => vote_out += 1,
                TangentCellClass::OnShared => vote_shared += 1,
                TangentCellClass::OnAntiShared => vote_anti += 1,
            }
        }
    }
    if vote_in > 0 && vote_out == 0 {
        Some((PointLocation::Inside, None))
    } else if vote_out > 0 && vote_in == 0 {
        Some((PointLocation::Outside, None))
    } else if vote_shared > 0 && vote_in == 0 && vote_out == 0 {
        Some((
            PointLocation::OnBoundary {
                face: partner_id,
                distance: proj_b.distance,
            },
            Some(true),
        ))
    } else if vote_anti > 0 && vote_in == 0 && vote_out == 0 {
        Some((
            PointLocation::OnBoundary {
                face: partner_id,
                distance: proj_b.distance,
            },
            Some(false),
        ))
    } else {
        None
    }
}

/// Detect coincident planar surfaces when at least one surface is a flat `SurfaceDef::Nurbs`.
fn flat_nurbs_coincident(
    surface_a: &SurfaceDef,
    domain_a: Option<Domain>,
    surface_b: &SurfaceDef,
    domain_b: Option<Domain>,
    tolerance: Tolerance,
) -> Option<bool> {
    if !matches!(surface_a, SurfaceDef::Nurbs(_)) && !matches!(surface_b, SurfaceDef::Nurbs(_)) {
        return None;
    }
    let linear_tol = (tolerance.linear * 10.0).max(1e-6);
    let angular_tol = tolerance.angular.max(1e-6);
    let as_plane = |surface: &SurfaceDef, domain: Option<Domain>| -> Option<(Point3, Vector3)> {
        match surface {
            SurfaceDef::Plane { origin, normal } => Some((*origin, normal.normalized()?)),
            SurfaceDef::Nurbs(nurbs) => {
                let ([du0, du1], [dv0, dv1]) = nurbs.domain();
                let (u0, u1, v0, v1) = match domain {
                    Some(d) => (d.u0, d.u1, d.v0, d.v1),
                    None => (du0, du1, dv0, dv1),
                };
                let mid = surface.eval((u0 + u1) * 0.5, (v0 + v1) * 0.5);
                let normal = mid.normal.normalized()?;
                for i in 0..=3 {
                    let u = u0 + (u1 - u0) * (i as f64 / 3.0);
                    for j in 0..=3 {
                        let v = v0 + (v1 - v0) * (j as f64 / 3.0);
                        let sample = surface.eval(u, v);
                        if (Vector3::from(sample.point) - Vector3::from(mid.point))
                            .dot(normal)
                            .abs()
                            > linear_tol
                        {
                            return None;
                        }
                        let sn = sample.normal.normalized()?;
                        if sn.dot(normal).abs() < 1.0 - angular_tol {
                            return None;
                        }
                    }
                }
                Some((mid.point, normal))
            }
            _ => None,
        }
    };
    let (oa, na) = as_plane(surface_a, domain_a)?;
    let (ob, nb) = as_plane(surface_b, domain_b)?;
    let dot = na.dot(nb);
    if dot.abs() < 1.0 - angular_tol {
        return None;
    }
    if (Vector3::from(ob) - Vector3::from(oa)).dot(na).abs() > linear_tol {
        return None;
    }
    Some(dot > 0.0)
}

// ---------------------------------------------------------------------------------------------
// Pre-boolean fuzzy tolerance alignment
// ---------------------------------------------------------------------------------------------

fn fuzzy_align_bodies(a: &mut Body, b: &mut Body, ft: f64, tolerance: Tolerance) {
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
    let ang_tol = tolerance.angular.max(1e-6);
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

fn update_line_edges_from_vertices(body: &mut Body, moved: &BTreeMap<EntityId, Point3>) {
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

fn face_vertex_ids(body: &Body, face: &Face) -> Vec<EntityId> {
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

fn face_aabb_quick(body: &Body, face: &Face) -> Option<Aabb3> {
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
/// Uses an AABB overlap graph to partition into connected components:
/// - `Union`: balanced pairwise reduction tree per component with `no_volumic_simplif: true` on
///   intermediates and `options.simplify_faces` on the final pass.
/// - `Intersection`: ascending-volume sequential reduction with early empty exit on disjointness.
/// - `Removal`: sequential subtraction of overlapping bodies from `bodies[0]`.
pub fn general_fuse_many(
    bodies: &[&Body],
    operation: BooleanOperation,
    options: FuseOptions,
    tolerance: Tolerance,
) -> Result<FuseResult, KernelError> {
    let refuse = |reason: String| KernelError::unsupported(Capability::Boolean(operation), reason);
    if !(tolerance.linear.is_finite()
        && tolerance.linear > 0.0
        && tolerance.angular.is_finite()
        && tolerance.angular > 0.0)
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
    if bodies.len() == 1 {
        return Ok(FuseResult {
            body: bodies[0].clone(),
            journal: TopologyJournal::default(),
        });
    }
    if bodies.len() == 2 {
        return general_fuse_with_options(bodies[0], bodies[1], operation, options, tolerance);
    }

    let expand = options.fuzzy_tolerance.unwrap_or(tolerance.linear).max(0.0);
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
                if comp.len() == 1 {
                    comp_results.push(FuseResult {
                        body: bodies[comp[0]].clone(),
                        journal: TopologyJournal::default(),
                    });
                    continue;
                }
                let mut layer: Vec<FuseResult> = comp
                    .iter()
                    .map(|&idx| FuseResult {
                        body: bodies[idx].clone(),
                        journal: TopologyJournal::default(),
                    })
                    .collect();
                while layer.len() > 1 {
                    let is_final_round = layer.len() == 2;
                    let step_opts = if is_final_round {
                        options
                    } else {
                        FuseOptions {
                            no_volumic_simplif: true,
                            ..options
                        }
                    };
                    let mut next_layer = Vec::with_capacity(layer.len().div_ceil(2));
                    let mut iter = layer.into_iter();
                    while let Some(left) = iter.next() {
                        if let Some(right) = iter.next() {
                            let res = general_fuse_with_options(
                                &left.body,
                                &right.body,
                                BooleanOperation::Union,
                                step_opts,
                                tolerance,
                            )?;
                            let mut journal =
                                merge_parallel_journals(&left.journal, &right.journal);
                            compose_journal(&mut journal, &res.journal);
                            next_layer.push(FuseResult {
                                body: res.body,
                                journal,
                            });
                        } else {
                            next_layer.push(left);
                        }
                    }
                    layer = next_layer;
                }
                if let Some(res) = layer.into_iter().next() {
                    comp_results.push(res);
                }
            }
            if comp_results.len() == 1 {
                Ok(comp_results.into_iter().next().unwrap())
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
            let mut order: Vec<usize> = (0..n).collect();
            order.sort_by(|&i, &j| aabb_volume(aabbs[i]).total_cmp(&aabb_volume(aabbs[j])));
            let mut acc = bodies[order[0]].clone();
            let mut journal = TopologyJournal::default();
            for (step_idx, &idx) in order[1..].iter().enumerate() {
                let acc_box = body_aabb(&acc).expanded(expand);
                if !acc_box.intersects(&aabbs[idx]) {
                    return Err(refuse(
                        "the Intersection leaves no boundary: intermediate result is disjoint"
                            .to_owned(),
                    ));
                }
                let is_final = step_idx + 2 == order.len();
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
                    BooleanOperation::Intersection,
                    step_opts,
                    tolerance,
                )?;
                compose_journal(&mut journal, &res.journal);
                acc = res.body;
            }
            Ok(FuseResult { body: acc, journal })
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
            Ok(FuseResult { body: acc, journal })
        }
    }
}

fn merge_parallel_journals(left: &TopologyJournal, right: &TopologyJournal) -> TopologyJournal {
    let mut merged = TopologyJournal::default();
    let mut left_origins: BTreeSet<EntityId> = BTreeSet::new();
    for change in left.changes() {
        match change {
            cadio_model::TopologyChange::Created { id } => merged.created(*id),
            cadio_model::TopologyChange::Split { from, into } => {
                left_origins.insert(*from);
                merged.split(*from, into.clone());
            }
            cadio_model::TopologyChange::Merged { from, into } => {
                left_origins.extend(from.iter().copied());
                merged.merged(from.clone(), *into);
            }
            cadio_model::TopologyChange::Deleted { id } => {
                left_origins.insert(*id);
                merged.deleted(*id);
            }
        }
    }
    for change in right.changes() {
        match change {
            cadio_model::TopologyChange::Created { id } => merged.created(*id),
            cadio_model::TopologyChange::Split { from, into } => {
                if !left_origins.contains(from) {
                    merged.split(*from, into.clone());
                }
            }
            cadio_model::TopologyChange::Merged { from, into } => {
                if from.iter().all(|id| !left_origins.contains(id)) {
                    merged.merged(from.clone(), *into);
                }
            }
            cadio_model::TopologyChange::Deleted { id } => {
                if !left_origins.contains(id) {
                    merged.deleted(*id);
                }
            }
        }
    }
    merged
}

fn compose_journal(dst: &mut TopologyJournal, src: &TopologyJournal) {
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
                    composed.merged(from.clone(), *children.iter().next().unwrap());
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

fn body_aabb(body: &Body) -> Aabb3 {
    let pts: Vec<Point3> = body.vertices.iter().map(|v| v.point).collect();
    if let Some(aabb) = Aabb3::from_points(pts) {
        return aabb;
    }
    Aabb3::new(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 0.0))
}

fn aabb_volume(aabb: Aabb3) -> f64 {
    let dx = (aabb.max.x - aabb.min.x).max(0.0);
    let dy = (aabb.max.y - aabb.min.y).max(0.0);
    let dz = (aabb.max.z - aabb.min.z).max(0.0);
    dx * dy * dz
}

fn merge_disjoint_results(results: &[FuseResult]) -> FuseResult {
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
            shells.push(Shell { faces });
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
    tolerance.linear = results
        .iter()
        .map(|r| r.body.tolerance.linear)
        .fold(tolerance.linear, f64::max);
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
