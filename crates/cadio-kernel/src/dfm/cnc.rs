//! Deterministic CNC machinability DFM evaluators on B-Rep solids.
//!
//! Three checks:
//! 1. [`min_internal_fillet`]: concave internal edges parallel to `tool_axis` (sharp corners report
//!    `measured_radius = 0.0`) and concave cylindrical faces parallel to `tool_axis` with
//!    `radius < min_radius`.
//! 2. [`no_undercuts`]: BVH-backed tool-axis visibility check supporting multi-setup `tool_axes`.
//! 3. [`max_pocket_aspect_ratio`]: pocket/hole/slot depth along `tool_axis` divided by minimum
//!    internal corner diameter or narrowest wall-to-wall span.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{Body, CurveDef, EntityId, Face, Point3, Sense, SurfaceDef, Tolerance, Vector3};

use crate::classify::{PreparedRayFace, sample_interior_point};
use crate::dfm::overhang::{body_min_projection, is_datum_plane_face};
use crate::dfm::{
    edge_users, normalize_axis, outward_normal_at_point, outward_normal_uv, validate_tolerance,
};
use crate::error::KernelError;
use crate::recognition::recognize_features;
use crate::spatial::{Aabb3, Bvh};
use crate::surface_eval::SurfaceEval;
use crate::wall::{face_box, parameter_box, rim_points};

/// Sampling grid steps per axis for undercut ray visibility checks.
const UNDERCUT_GRID_STEPS: usize = 5;

/// Configuration for [`evaluate_cnc_machinability`].
#[derive(Clone, Debug, PartialEq)]
pub struct CncConfig {
    /// Minimum allowed internal vertical corner radius along the primary tool axis.
    pub min_internal_fillet: Option<f64>,
    /// Tool approach axes (at least one for undercut checks; first axis used for fillet/pocket).
    pub tool_axes: Vec<Vector3>,
    /// Maximum allowed pocket/slot `depth / min_width_or_diameter` ratio.
    pub max_pocket_aspect_ratio: Option<f64>,
}

/// One internal vertical corner or concave fillet that is too sharp for the required tool radius.
#[derive(Clone, Debug, PartialEq)]
pub struct InternalFilletViolation {
    /// Sharp concave edge (present when `measured_radius == 0.0`).
    pub edge: Option<EntityId>,
    /// Concave cylindrical face (present when `measured_radius > 0.0`).
    pub face: Option<EntityId>,
    pub measured_radius: f64,
    pub required_radius: f64,
}

/// Why a face failed the undercut visibility check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndercutReason {
    /// Outward normal faces away from every configured tool approach axis.
    BackFacing,
    /// At least one sample point on the face is occluded along every configured tool axis.
    Occluded,
}

/// One face that cannot be machined without an undercut under the given tool axes.
#[derive(Clone, Debug, PartialEq)]
pub struct UndercutViolation {
    pub face: EntityId,
    pub reason: UndercutReason,
}

/// One pocket, hole, or slot whose depth-to-width/diameter aspect ratio exceeds the limit.
#[derive(Clone, Debug, PartialEq)]
pub struct PocketAspectViolation {
    pub faces: Vec<EntityId>,
    pub depth: f64,
    pub min_width_or_diameter: f64,
    pub aspect_ratio: f64,
    pub max_ratio: f64,
}

/// Combined CNC machinability report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CncReport {
    pub fillet_violations: Vec<InternalFilletViolation>,
    pub undercut_violations: Vec<UndercutViolation>,
    pub pocket_aspect_violations: Vec<PocketAspectViolation>,
}

impl CncReport {
    /// Whether all requested CNC machinability checks passed with zero violations.
    pub fn is_clean(&self) -> bool {
        self.fillet_violations.is_empty()
            && self.undercut_violations.is_empty()
            && self.pocket_aspect_violations.is_empty()
    }
}

/// Run all enabled CNC machinability checks in `config` against `body`.
pub fn evaluate_cnc_machinability(
    body: &Body,
    config: &CncConfig,
    tolerance: Tolerance,
) -> Result<CncReport, KernelError> {
    validate_tolerance(tolerance)?;
    if config.tool_axes.is_empty() {
        return Err(KernelError::Degenerate {
            what: "CncConfig::tool_axes must contain at least one tool axis",
        });
    }
    let primary_axis = config.tool_axes[0];
    let fillet_violations = if let Some(min_r) = config.min_internal_fillet {
        min_internal_fillet(body, min_r, primary_axis, tolerance)?
    } else {
        Vec::new()
    };
    let undercut_violations = no_undercuts(body, &config.tool_axes, tolerance)?;
    let pocket_aspect_violations = if let Some(max_ratio) = config.max_pocket_aspect_ratio {
        max_pocket_aspect_ratio(body, max_ratio, primary_axis, tolerance)?
    } else {
        Vec::new()
    };
    Ok(CncReport {
        fillet_violations,
        undercut_violations,
        pocket_aspect_violations,
    })
}

/// Find sharp concave internal edges (`measured_radius == 0.0`) and concave cylindrical faces
/// parallel to `tool_axis` whose radius is strictly below `min_radius`.
pub fn min_internal_fillet(
    body: &Body,
    min_radius: f64,
    tool_axis: Vector3,
    tolerance: Tolerance,
) -> Result<Vec<InternalFilletViolation>, KernelError> {
    validate_tolerance(tolerance)?;
    let tool_axis = normalize_axis(tool_axis, "tool_axis must be a non-zero finite vector")?;
    if !(min_radius.is_finite() && min_radius > 0.0) {
        return Err(KernelError::Degenerate {
            what: "min_radius must be a positive finite distance",
        });
    }

    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    if faces.is_empty() {
        return Err(KernelError::Degenerate {
            what: "body has no faces to check for internal fillets",
        });
    }

    let linear_tol = tolerance.linear() * body.extent().max(1.0);
    let ang_tol = tolerance.angular().max(1e-3);
    let cos_parallel = ang_tol.cos();
    let sin_concave = ang_tol.sin();

    let mut violations = Vec::new();

    // 1. Walk shared edges parallel to `tool_axis` and flag sharp concave corners.
    let users = edge_users(&faces);
    for (edge_id, entries) in &users {
        if entries.len() != 2 {
            continue;
        }
        let (f0_idx, s0) = entries[0];
        let (f1_idx, _) = entries[1];
        if f0_idx == f1_idx {
            continue;
        }
        let Some((edge_mid, edge_dir)) = line_edge_mid_and_dir(body, *edge_id) else {
            continue;
        };
        if edge_dir.dot(tool_axis).abs() < cos_parallel {
            continue;
        }

        let Some(surf0) = body.surface(faces[f0_idx].surface) else {
            continue;
        };
        let Some(surf1) = body.surface(faces[f1_idx].surface) else {
            continue;
        };
        let Some(n0) = outward_normal_at_point(surf0, faces[f0_idx], edge_mid, linear_tol) else {
            continue;
        };
        let Some(n1) = outward_normal_at_point(surf1, faces[f1_idx], edge_mid, linear_tol) else {
            continue;
        };

        // Tangent / smooth joins are not sharp corners.
        if n0.dot(n1) >= cos_parallel {
            continue;
        }

        let t0 = match s0 {
            Sense::Forward => edge_dir,
            Sense::Reversed => edge_dir * -1.0,
        };
        // Right-hand rule on closed solid boundary: `n0 × t0` points into face 0.
        // When `dot(n0 × t0, n1) > sin(ang_tol)`, face 1 bends toward face 0's outward side
        // (concave internal corner).
        if n0.cross(t0).dot(n1) > sin_concave {
            violations.push(InternalFilletViolation {
                edge: Some(*edge_id),
                face: None,
                measured_radius: 0.0,
                required_radius: min_radius,
            });
        }
    }

    // 2. Check concave cylindrical faces parallel to `tool_axis` with radius < min_radius.
    for face in &faces {
        let Some(SurfaceDef::Cylinder { axis, radius, .. }) = body.surface(face.surface) else {
            continue;
        };
        if face.sense != Sense::Reversed {
            continue;
        }
        let Some(axis_unit) = axis.normalized() else {
            continue;
        };
        if axis_unit.dot(tool_axis).abs() < cos_parallel {
            continue;
        }
        if *radius + linear_tol < min_radius {
            violations.push(InternalFilletViolation {
                edge: None,
                face: Some(face.id),
                measured_radius: *radius,
                required_radius: min_radius,
            });
        }
    }

    Ok(violations)
}

/// Check that every non-datum face of `body` is accessible without undercuts from at least one
/// approach axis in `tool_axes`.
///
/// A sample point on a face is accessible from `axis` if:
/// - its outward normal satisfies `dot(n, axis) >= -ang_tol`, AND
/// - a ray cast from `p + n * eps` along `+axis` hits no non-grazing face of `body` at `t > tol`.
///
/// A face passes if every deterministic sample point on it is accessible from at least one axis
/// in `tool_axes`.
pub fn no_undercuts(
    body: &Body,
    tool_axes: &[Vector3],
    tolerance: Tolerance,
) -> Result<Vec<UndercutViolation>, KernelError> {
    validate_tolerance(tolerance)?;
    if tool_axes.is_empty() {
        return Err(KernelError::Degenerate {
            what: "tool_axes must contain at least one approach axis",
        });
    }
    let mut axes = Vec::with_capacity(tool_axes.len());
    for &axis in tool_axes {
        axes.push(normalize_axis(
            axis,
            "every tool axis must be a non-zero finite vector",
        )?);
    }

    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    if faces.is_empty() {
        return Err(KernelError::Degenerate {
            what: "body has no faces to check for undercuts",
        });
    }

    let surfaces: Vec<Option<&SurfaceDef>> =
        faces.iter().map(|f| body.surface(f.surface)).collect();
    let bounds: Vec<Option<Aabb3>> = faces
        .iter()
        .zip(&surfaces)
        .map(|(f, s)| s.map(|surf| face_box(body, f, surf, tolerance)))
        .collect();
    let bvh_items: Vec<(usize, Aabb3)> = bounds
        .iter()
        .enumerate()
        .filter_map(|(i, b)| b.map(|box_| (i, box_)))
        .collect();
    let bvh = Bvh::build(&bvh_items);

    let prepared: Vec<Option<PreparedRayFace<'_>>> = faces
        .iter()
        .map(|f| PreparedRayFace::new(body, f, tolerance))
        .collect();

    let scale = body.extent().max(1.0);
    let linear_tol = tolerance.linear() * scale;
    let ang_tol = tolerance.angular().max(1e-3);
    let eps = (tolerance.linear() * 10.0).max(1e-4);
    let ray_tol = (eps * 2.0).max(linear_tol * 4.0);

    // Precompute minimum projection along each axis to recognize fixture/datum contact planes.
    let min_projs: Vec<Option<f64>> = axes
        .iter()
        .map(|&ax| body_min_projection(body, &faces, ax, tolerance))
        .collect();

    let mut violations = Vec::new();

    for (face_idx, face) in faces.iter().enumerate() {
        let Some(surface) = surfaces[face_idx] else {
            continue;
        };

        // For single-setup milling, the flat bottom datum plane resting on the fixture at
        // `min_proj` is not an undercut.
        if axes.len() == 1
            && let Some(min_p) = min_projs[0]
            && is_datum_plane_face(body, face, surface, axes[0], min_p, linear_tol, ang_tol)
        {
            continue;
        }

        let samples = undercut_samples(body, face, surface, prepared[face_idx].as_ref(), tolerance);
        if samples.is_empty() {
            continue;
        }

        let mut any_occluded = false;
        let mut any_back_facing = false;

        for (pt, n) in &samples {
            let mut accessible = false;
            let mut sample_back_facing = true;

            for &axis in &axes {
                if n.dot(axis) < -ang_tol {
                    continue;
                }
                sample_back_facing = false;
                let ray_origin = *pt + *n * eps;
                if !is_occluded(
                    ray_origin,
                    axis,
                    face.id,
                    &bvh,
                    &prepared,
                    ray_tol,
                    eps * 10.0,
                ) {
                    accessible = true;
                    break;
                }
            }

            if !accessible {
                if sample_back_facing {
                    any_back_facing = true;
                } else {
                    any_occluded = true;
                }
            }
        }

        if any_back_facing || any_occluded {
            let reason = if any_occluded {
                UndercutReason::Occluded
            } else {
                UndercutReason::BackFacing
            };
            violations.push(UndercutViolation {
                face: face.id,
                reason,
            });
        }
    }

    Ok(violations)
}

/// Check pocket, hole, and slot depth-to-width/diameter aspect ratios along `tool_axis`.
pub fn max_pocket_aspect_ratio(
    body: &Body,
    max_ratio: f64,
    tool_axis: Vector3,
    tolerance: Tolerance,
) -> Result<Vec<PocketAspectViolation>, KernelError> {
    validate_tolerance(tolerance)?;
    let tool_axis = normalize_axis(tool_axis, "tool_axis must be a non-zero finite vector")?;
    if !(max_ratio.is_finite() && max_ratio > 0.0) {
        return Err(KernelError::Degenerate {
            what: "max_ratio must be a positive finite number",
        });
    }

    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    if faces.is_empty() {
        return Err(KernelError::Degenerate {
            what: "body has no faces to check for pocket aspect ratio",
        });
    }

    let face_by_id: BTreeMap<EntityId, &Face> = faces.iter().map(|f| (f.id, *f)).collect();
    let linear_tol = tolerance.linear() * body.extent().max(1.0);
    let ang_tol = tolerance.angular().max(1e-3);
    let cos_parallel = ang_tol.cos();

    let mut violations = Vec::new();
    let mut covered_floors: BTreeSet<EntityId> = BTreeSet::new();

    let features = recognize_features(body, tolerance)?;
    // 1. Circular holes parallel to `tool_axis`.
    for hole in &features.holes {
        if hole.axis_dir.dot(tool_axis).abs() < cos_parallel {
            continue;
        }
        if let Some(radius) = hole.radius()
            && radius > linear_tol
        {
            let diameter = 2.0 * radius;
            let ratio = hole.depth / diameter;
            if ratio > max_ratio + 1e-6 {
                violations.push(PocketAspectViolation {
                    faces: hole.all_faces.clone(),
                    depth: hole.depth,
                    min_width_or_diameter: diameter,
                    aspect_ratio: ratio,
                    max_ratio,
                });
            }
        }
        for f in &hole.floor_faces {
            covered_floors.insert(*f);
        }
    }

    // 2. Planar pockets whose floor aligns with `tool_axis`.
    for pocket in &features.pockets {
        let aligned = pocket.floor_faces.iter().any(|fid| {
            face_by_id.get(fid).is_some_and(|f| {
                body.surface(f.surface).is_some_and(|s| {
                    matches!(s, SurfaceDef::Plane { normal, .. }
                        if normal.normalized().is_some_and(|n| n.dot(tool_axis).abs() >= cos_parallel))
                })
            })
        });
        if !aligned {
            continue;
        }
        for f in &pocket.floor_faces {
            covered_floors.insert(*f);
        }
        if let Some(width) = pocket_min_width(
            body,
            &pocket.wall_faces,
            &pocket.floor_faces,
            &face_by_id,
            tool_axis,
            ang_tol,
        ) && width > linear_tol
        {
            let ratio = pocket.depth / width;
            if ratio > max_ratio + 1e-6 {
                violations.push(PocketAspectViolation {
                    faces: pocket.all_faces.clone(),
                    depth: pocket.depth,
                    min_width_or_diameter: width,
                    aspect_ratio: ratio,
                    max_ratio,
                });
            }
        }
    }

    // 3. Fallback for open-ended slots (not enclosed by an internal loop on a top face).
    check_open_slots(
        body,
        &faces,
        tool_axis,
        max_ratio,
        &covered_floors,
        linear_tol,
        ang_tol,
        &mut violations,
    );

    Ok(violations)
}

/// Compute minimum width or internal corner diameter of a pocket perpendicular to `tool_axis`.
fn pocket_min_width(
    body: &Body,
    wall_ids: &[EntityId],
    floor_ids: &[EntityId],
    face_by_id: &BTreeMap<EntityId, &Face>,
    tool_axis: Vector3,
    ang_tol: f64,
) -> Option<f64> {
    let mut best = f64::INFINITY;
    let cos_parallel = ang_tol.cos();

    // Check concave cylindrical corner walls (diameter = 2 * radius).
    let mut planar_walls: Vec<(Vector3, Point3)> = Vec::new();
    for wid in wall_ids {
        let Some(face) = face_by_id.get(wid) else {
            continue;
        };
        match body.surface(face.surface) {
            Some(SurfaceDef::Cylinder { axis, radius, .. })
                if face.sense == Sense::Reversed
                    && axis
                        .normalized()
                        .is_some_and(|a| a.dot(tool_axis).abs() >= cos_parallel) =>
            {
                let d = 2.0 * *radius;
                if d > 0.0 && d < best {
                    best = d;
                }
            }
            Some(SurfaceDef::Plane { origin, normal }) => {
                if let Some(unit_n) = normal.normalized() {
                    let outward = match face.sense {
                        Sense::Forward => unit_n,
                        Sense::Reversed => unit_n * -1.0,
                    };
                    if outward.dot(tool_axis).abs() <= ang_tol.sin() {
                        planar_walls.push((outward, *origin));
                    }
                }
            }
            _ => {}
        }
    }

    // Opposing parallel planar walls give exact slot width regardless of orientation.
    for i in 0..planar_walls.len() {
        for j in (i + 1)..planar_walls.len() {
            let (n_a, o_a) = planar_walls[i];
            let (n_b, o_b) = planar_walls[j];
            if n_a.dot(n_b) <= -cos_parallel {
                let dist = (Vector3::from(o_b) - Vector3::from(o_a)).dot(n_a).abs();
                if dist > 1e-6 && dist < best {
                    best = dist;
                }
            }
        }
    }

    if best.is_finite() {
        return Some(best);
    }

    // Fallback: projected bounding box span of floor/wall rim points perpendicular to `tool_axis`.
    let (u_ax, v_ax) = CurveDef::basis(tool_axis);
    let mut min_u = f64::INFINITY;
    let mut max_u = f64::NEG_INFINITY;
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for fid in floor_ids.iter().chain(wall_ids.iter()) {
        if let Some(face) = face_by_id.get(fid) {
            for pt in rim_points(body, face, 8) {
                let p = Vector3::from(pt);
                let u = p.dot(u_ax);
                let v = p.dot(v_ax);
                min_u = min_u.min(u);
                max_u = max_u.max(u);
                min_v = min_v.min(v);
                max_v = max_v.max(v);
            }
        }
    }
    if min_u.is_finite() && min_v.is_finite() {
        let span = (max_u - min_u).min(max_v - min_v);
        if span > 1e-6 {
            return Some(span);
        }
    }
    None
}

/// Detect open-ended slots (a floor face with normal `+tool_axis` bounded by two opposing vertical
/// planar walls facing each other) not already covered by `recognize_features`.
#[allow(clippy::too_many_arguments)]
fn check_open_slots(
    body: &Body,
    faces: &[&Face],
    tool_axis: Vector3,
    max_ratio: f64,
    covered_floors: &BTreeSet<EntityId>,
    linear_tol: f64,
    ang_tol: f64,
    violations: &mut Vec<PocketAspectViolation>,
) {
    let cos_parallel = ang_tol.cos();
    let users = edge_users(faces);

    for (floor_idx, floor_face) in faces.iter().enumerate() {
        if covered_floors.contains(&floor_face.id) {
            continue;
        }
        let Some(SurfaceDef::Plane {
            origin: floor_origin,
            normal: floor_normal,
        }) = body.surface(floor_face.surface)
        else {
            continue;
        };
        let Some(unit_n) = floor_normal.normalized() else {
            continue;
        };
        let outward_floor = match floor_face.sense {
            Sense::Forward => unit_n,
            Sense::Reversed => unit_n * -1.0,
        };
        if outward_floor.dot(tool_axis) < cos_parallel {
            continue;
        }

        // Gather adjacent vertical planar walls and concave cylindrical corner walls meeting this
        // floor face.
        let mut wall_indices: BTreeSet<usize> = BTreeSet::new();
        let mut concave_cyls: BTreeSet<usize> = BTreeSet::new();
        for loop_ in &floor_face.loops {
            for coedge in &loop_.coedges {
                let Some(entries) = users.get(&coedge.edge) else {
                    continue;
                };
                for &(other_idx, _) in entries {
                    if other_idx == floor_idx {
                        continue;
                    }
                    match body.surface(faces[other_idx].surface) {
                        Some(SurfaceDef::Plane { normal: wn, .. })
                            if wn
                                .normalized()
                                .is_some_and(|w| w.dot(tool_axis).abs() <= ang_tol.sin()) =>
                        {
                            wall_indices.insert(other_idx);
                        }
                        Some(SurfaceDef::Cylinder { axis, .. })
                            if faces[other_idx].sense == Sense::Reversed
                                && axis
                                    .normalized()
                                    .is_some_and(|a| a.dot(tool_axis).abs() >= cos_parallel) =>
                        {
                            concave_cyls.insert(other_idx);
                        }
                        _ => {}
                    }
                }
            }
        }
        if wall_indices.len() < 2 && concave_cyls.is_empty() {
            continue;
        }

        let floor_z = Vector3::from(*floor_origin).dot(tool_axis);
        let walls: Vec<(usize, Vector3, Point3)> = wall_indices
            .iter()
            .filter_map(|&idx| {
                let SurfaceDef::Plane { origin, normal } = body.surface(faces[idx].surface)? else {
                    return None;
                };
                let n = normal.normalized()?;
                let outward = match faces[idx].sense {
                    Sense::Forward => n,
                    Sense::Reversed => n * -1.0,
                };
                Some((idx, outward, *origin))
            })
            .collect();

        // Check opposing wall pairs whose outward normals point toward each other (slot interior).
        let mut min_width = f64::INFINITY;
        let mut max_depth = 0.0_f64;
        let mut slot_faces: BTreeSet<EntityId> = BTreeSet::new();

        for i in 0..walls.len() {
            for j in (i + 1)..walls.len() {
                let (idx_a, n_a, o_a) = walls[i];
                let (idx_b, n_b, o_b) = walls[j];
                if n_a.dot(n_b) > -cos_parallel {
                    continue;
                }
                // Verify walls face each other: `(o_b - o_a) · n_a > 0`.
                let gap = (Vector3::from(o_b) - Vector3::from(o_a)).dot(n_a);
                if gap <= linear_tol {
                    continue;
                }
                let mut pair_top = floor_z;
                for &widx in &[idx_a, idx_b] {
                    for pt in rim_points(body, faces[widx], 8) {
                        pair_top = pair_top.max(Vector3::from(pt).dot(tool_axis));
                    }
                }
                let depth = pair_top - floor_z;
                if depth > linear_tol && gap < min_width {
                    min_width = gap;
                    max_depth = max_depth.max(depth);
                    slot_faces.insert(floor_face.id);
                    slot_faces.insert(faces[idx_a].id);
                    slot_faces.insert(faces[idx_b].id);
                }
            }
        }

        // Also account for concave cylindrical corner diameters (2 * R) sharing an edge with this
        // floor face so filleted pockets evaluate depth against their minimum tool diameter.
        for &cidx in &concave_cyls {
            let Some(SurfaceDef::Cylinder { radius, .. }) = body.surface(faces[cidx].surface)
            else {
                continue;
            };
            let diameter = 2.0 * *radius;
            if diameter <= linear_tol {
                continue;
            }
            let mut cyl_top = floor_z;
            for pt in rim_points(body, faces[cidx], 8) {
                cyl_top = cyl_top.max(Vector3::from(pt).dot(tool_axis));
            }
            let depth = cyl_top - floor_z;
            if depth > linear_tol {
                max_depth = max_depth.max(depth);
                if diameter < min_width {
                    min_width = diameter;
                }
                slot_faces.insert(floor_face.id);
                slot_faces.insert(faces[cidx].id);
            }
        }

        if min_width.is_finite() && max_depth > linear_tol {
            let ratio = max_depth / min_width;
            if ratio > max_ratio + 1e-6 {
                violations.push(PocketAspectViolation {
                    faces: slot_faces.into_iter().collect(),
                    depth: max_depth,
                    min_width_or_diameter: min_width,
                    aspect_ratio: ratio,
                    max_ratio,
                });
            }
        }
    }
}

/// Deterministic interior sample points and outward unit normals for undercut visibility tests.
fn undercut_samples(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    prepared: Option<&PreparedRayFace<'_>>,
    tolerance: Tolerance,
) -> Vec<(Point3, Vector3)> {
    let mut out = Vec::new();
    if let Some((pt, (u, v))) = sample_interior_point(body, face, tolerance)
        && let Some(n) = outward_normal_uv(surface, face, u, v)
    {
        out.push((pt, n));
    }
    let ((u0, u1), (v0, v1)) = parameter_box(body, face, surface, tolerance);
    if u0.is_finite() && u1.is_finite() && v0.is_finite() && v1.is_finite() {
        for i in 0..UNDERCUT_GRID_STEPS {
            let u = u0 + (u1 - u0) * (i as f64 + 0.5) / UNDERCUT_GRID_STEPS as f64;
            for j in 0..UNDERCUT_GRID_STEPS {
                let v = v0 + (v1 - v0) * (j as f64 + 0.5) / UNDERCUT_GRID_STEPS as f64;
                if prepared.is_some_and(|p| !p.contains_uv((u, v))) {
                    continue;
                }
                let sample = surface.eval(u, v);
                if let Some(n) = outward_normal_uv(surface, face, u, v) {
                    out.push((sample.point, n));
                }
            }
        }
    }
    out
}

/// Return `true` if a ray from `origin` along `direction` hits a non-grazing face of the body.
fn is_occluded(
    origin: Point3,
    direction: Vector3,
    source_face: EntityId,
    bvh: &Bvh,
    prepared: &[Option<PreparedRayFace<'_>>],
    ray_tol: f64,
    self_tol: f64,
) -> bool {
    let candidates = bvh.query_ray(origin, direction, f64::INFINITY);
    for idx in candidates {
        let Some(ray_face) = prepared[idx].as_ref() else {
            continue;
        };
        for hit in ray_face.hits(origin, direction) {
            if hit.grazing {
                continue;
            }
            let min_t = if hit.face == source_face {
                self_tol
            } else {
                ray_tol
            };
            if hit.t > min_t {
                return true;
            }
        }
    }
    false
}

/// Midpoint and unit direction of a straight edge, or `None` for curved/degenerate edges.
fn line_edge_mid_and_dir(body: &Body, edge_id: EntityId) -> Option<(Point3, Vector3)> {
    let edge = body.edge(edge_id)?;
    let curve = body.curve(edge.curve)?;
    let CurveDef::Line { direction, .. } = curve else {
        return None;
    };
    let dir = direction.normalized()?;
    let mid = curve.point_at(0.5);
    Some((mid, dir))
}
