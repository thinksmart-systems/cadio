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

mod assemble;
mod cells;
mod multi;
mod post;
mod prepare;
mod split;

use assemble::*;
use cells::*;
use multi::*;
use post::*;
use prepare::*;
use split::*;

pub use multi::general_fuse_many;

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

/// Evaluate a validated boolean command on the bodies in `params.inputs()` order.
/// The operation and alignment policy apply to every pair, including the default pair.
pub fn combine(
    params: &cadio_model::commands::BooleanParams,
    bodies: &[&Body],
    tolerance: Tolerance,
) -> Result<FuseResult, KernelError> {
    let operation = match cadio_model::commands::boolean_word(&params.operation) {
        Ok("union") => BooleanOperation::Union,
        Ok("intersection") => BooleanOperation::Intersection,
        Ok("difference") => BooleanOperation::Removal,
        _ => {
            return Err(KernelError::Degenerate {
                what: "unknown boolean operation",
            });
        }
    };
    if bodies.len() != params.tools.len() + 2 {
        return Err(KernelError::Degenerate {
            what: "boolean operand count does not match the command",
        });
    }
    let options = FuseOptions {
        fuzzy_tolerance: params.fuzzy_tolerance,
        ..Default::default()
    };
    general_fuse_many(bodies, operation, options, tolerance)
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
#[tracing::instrument(level = "debug", skip_all)]
pub fn general_fuse_with_options(
    a: &Body,
    b: &Body,
    operation: BooleanOperation,
    options: FuseOptions,
    tolerance: Tolerance,
) -> Result<FuseResult, KernelError> {
    fuse_region(a, b, Selection::Set(operation), options, tolerance)?.ok_or_else(|| {
        KernelError::unsupported(Capability::Boolean(operation), format!(
            "the {operation:?} leaves no boundary: the two solids do not meet in the way asked for"
        ))
    })
}

/// A cut feature must remove material. A set difference may be the entire left operand.
pub(crate) enum Selection {
    Set(BooleanOperation),
    Cut,
}

/// An empty selection is a valid region for measurement. A modeling
/// operation must still refuse it because there is no solid to construct.
pub(crate) fn fuse_region(
    a: &Body,
    b: &Body,
    selection: Selection,
    options: FuseOptions,
    tolerance: Tolerance,
) -> Result<Option<FuseResult>, KernelError> {
    let operation = match selection {
        Selection::Set(operation) => operation,
        Selection::Cut => BooleanOperation::Removal,
    };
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
    debug_assert!(tolerance.linear > 0.0 && tolerance.angular > 0.0);
    check_operands(&[a, b], operation)?;
    match (a.kind, b.kind) {
        (BodyKind::Solid, BodyKind::Solid) => {}
        (BodyKind::Solid, BodyKind::Sheet) => {
            let (keep_front, keep_back) = sheet_split_sides(operation);
            return split_solid_by_sheet_with_options(
                a, b, keep_front, keep_back, options, tolerance,
            )
            .map(Some);
        }
        (BodyKind::Sheet, BodyKind::Solid) => {
            let (keep_front, keep_back) = sheet_split_sides(operation);
            return split_solid_by_sheet_with_options(
                b, a, keep_front, keep_back, options, tolerance,
            )
            .map(Some);
        }
        _ => {
            return Err(refuse(format!(
                "the general fuse requires two solids or a solid and a sheet, got {} and {}",
                body_kind_name(a.kind),
                body_kind_name(b.kind),
            )));
        }
    }
    if operation == BooleanOperation::Intersection
        && let Some(result) = bicylinder_lenses(a, b, tolerance)
    {
        return Ok(Some(result));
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
                for branch in &branches {
                    if outside_trim(&prepared_a.body, face_a, domain_a, branch, tolerance)
                        || outside_trim(&prepared_b.body, face_b, domain_b, branch, tolerance)
                    {
                        continue;
                    }
                    let mut cut_a = SplitCurve::from_ssi_a(branch);
                    let mut cut_b = SplitCurve::from_ssi_b(branch);
                    if let Some(section) = cylinder_section(surface_a, surface_b, &cut_a, tolerance)
                    {
                        if let Some(pc_a) = sampled_pcurve(surface_a, &section, tolerance) {
                            cut_a = SplitCurve::new(section.clone(), pc_a, true);
                        }
                        if let Some(pc_b) = sampled_pcurve(surface_b, &section, tolerance) {
                            cut_b = SplitCurve::new(section, pc_b, true);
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

    let mut removed_material = false;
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
            let point = item
                .probe
                .or_else(|| sample_interior_point(body, face, tolerance).map(|(point, _)| point))
                .ok_or_else(|| {
                    refuse("cannot classify a cell without a point inside its trim".into())
                })?;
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
            // A subtraction changes the stock if it drops part of its boundary
            // or introduces a tool wall. The latter includes internal cavities.
            if matches!(selection, Selection::Cut) {
                removed_material |= (side == Side::Left) != kept_it;
            }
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
    if matches!(selection, Selection::Cut) && !removed_material {
        return Err(refuse(
            "the tool lies outside the stock material and removes nothing".into(),
        ));
    }
    if kept.is_empty() {
        return Ok(None);
    }
    let kept = merge_cells(kept, tolerance);
    let kept = if operation == BooleanOperation::Intersection {
        kept
    } else {
        split_far_caps(kept, tolerance)
    };
    let kept = upright_frames(kept);
    let next_id = max_entity_id(a).max(max_entity_id(b)) + 1;
    let mut built = assemble_cells(
        &kept,
        &faces_a,
        &faces_b,
        next_id,
        effective_options,
        tolerance,
    )?;
    crate::validate::validate(&built.body).map_err(|error| {
        if error == crate::validate::ValidationError::EdgeUse {
            return refuse(crate::solid_boolean::boundary_error(
                &built.body,
                a,
                b,
                tolerance,
            ));
        }
        refuse(format!(
            "the assembled cell is not a valid solid: {}",
            error.check()
        ))
    })?;
    // A planar cell result may still be the same extrusion of a different
    // outline. Keep the input axis only after reproducing the actual solid.
    if let (Some(first), Some(second)) = (a.sweep, b.sweep)
        && (first.plane.normal - second.plane.normal).length() <= tolerance.angular
    {
        built.body.sweep = crate::fillet::verified_sweep_profile(&built.body, Some(first))
            .ok()
            .map(|(_, sweep)| sweep);
    }
    Ok(Some(built))
}

/// The same conic trims both faces. Use the cylinder's own radius, since
/// fitting samples of the intersection spline can leave a gap at the wall.
fn cylinder_section(
    a: &SurfaceDef,
    b: &SurfaceDef,
    cut: &SplitCurve,
    tolerance: Tolerance,
) -> Option<CurveDef> {
    let (wall, other) = match (a, b) {
        (wall @ SurfaceDef::Cylinder { .. }, other)
        | (other, wall @ SurfaceDef::Cylinder { .. }) => (wall, other),
        _ => return None,
    };
    let SurfaceDef::Cylinder {
        origin,
        axis,
        radius,
    } = *wall
    else {
        return None;
    };
    let axis = axis.normalized()?;
    let height = match *other {
        SurfaceDef::Plane {
            origin: point,
            normal,
        } => {
            let normal = normal.normalized()?;
            if axis.cross(normal).length() > tolerance.angular {
                let along = normal.dot(axis);
                if !cut.closed || along.abs() <= tolerance.angular {
                    return None;
                }
                let centre = origin + axis * ((point - origin).dot(normal) / along);
                // Orient the rim around the cylinder, independently of cap sense.
                return Some(CurveDef::ellipse(
                    centre,
                    normal * along.signum(),
                    axis - normal * along,
                    radius / along.abs(),
                    radius,
                ));
            }
            // A restricted patch may cover only an arc of this section.
            let CurveDef::Circle { span, .. } = circle_restatement(cut, tolerance)? else {
                return None;
            };
            if span.abs() != std::f64::consts::TAU {
                return None;
            }
            (point - origin).dot(axis)
        }
        SurfaceDef::Sphere { centre, radius: r } => {
            let offset = centre - origin;
            if offset.cross(axis).length() > tolerance.linear || r <= radius + tolerance.linear {
                return None;
            }
            let dz = (r * r - radius * radius).sqrt();
            let z = (cut.curve_3d.point_at(0.5) - centre).dot(axis);
            offset.dot(axis) + if z >= 0. { dz } else { -dz }
        }
        _ => return None,
    };
    level_circle(wall, height)
}

fn check_operands(bodies: &[&Body], operation: BooleanOperation) -> Result<(), KernelError> {
    for body in bodies.iter().filter(|body| body.kind == BodyKind::Solid) {
        if body.shells.iter().all(|shell| shell.faces.is_empty()) {
            return Err(KernelError::unsupported(
                Capability::Boolean(operation),
                "a solid with no face bounds nothing",
            ));
        }
        if !crate::solid_boolean::is_closed_manifold(body) {
            return Err(KernelError::unsupported(
                Capability::Boolean(operation),
                "an operand has an open boundary or degenerate topology and cannot bound a closed solid",
            ));
        }
    }
    Ok(())
}

pub(crate) fn body_kind_name(kind: BodyKind) -> &'static str {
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
#[tracing::instrument(level = "debug", skip_all)]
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
                    if outside_trim(
                        &prepared_solid.body,
                        face_solid,
                        domain_solid,
                        branch,
                        tolerance,
                    ) || outside_trim(
                        &prepared_sheet.body,
                        face_sheet,
                        domain_sheet,
                        branch,
                        tolerance,
                    ) {
                        continue;
                    }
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
        shells.push(Shell::new(faces));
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
        shells: vec![Shell::new(faces)],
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
    orient_loops(&mut body, &BTreeMap::new());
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
