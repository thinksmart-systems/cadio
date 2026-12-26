//! Exact B-Rep multi-axis CAM toolpath generation, gouge checking, and closed-form scallop bounds.
//!
//! Computes cutter-location (CL) toolpaths directly from B-Rep `SurfaceEval` and face loops for
//! all six neutral operations (`Facing`, `Pocket25D`, `Contour25D`, `DrillCycle`, `BallEnd3Axis`,
//! `Indexed5Axis`), verifying exact B-Rep gouge clearance (`<= gouge_tolerance_mm`) and analytical
//! ball-end scallop height compliance (`<= target_scallop_mm`).

pub mod ball_end;
pub mod gouge;
pub mod indexed5;
pub mod ops25d;

use std::fmt;

use cadio_model::{
    Body, BodyKind, CamOperation, CamUnit, CamVerificationSummary, CurveDef, EdgeId, Face, FaceId,
    Loop, Point3, Sense, SurfaceDef, ToolSpec, Toolpath, ToolpathMove, Unit, Vector3,
};

use crate::spatial::Aabb3;

pub use ball_end::{BallEndScallopMetrics, analytical_stepover_mm, measure_scallop_height_mm};
pub use gouge::{BRepGougeChecker, GougeCheckReport, GougeHit};
pub use indexed5::{
    compute_indexed_rotary, plane_from_zxz_euler, rotary_spindle_normal, rotary_work_plane,
    transform_body_to_work_plane, transform_body_to_zxz_euler,
};

/// Typed errors returned by exact B-Rep CAM toolpath generation and verification.
#[derive(Clone, Debug, PartialEq)]
pub enum CamError {
    InvalidParameters {
        reason: String,
    },
    UnknownFace {
        face_id: FaceId,
    },
    UnknownEdge {
        edge_id: EdgeId,
    },
    InaccessibleFeature {
        operation: String,
        face_id: Option<FaceId>,
        reason: String,
    },
    GougeDetected {
        operation: String,
        move_index: usize,
        face_id: FaceId,
        penetration_mm: f64,
    },
    UnsupportedGeometry {
        reason: String,
    },
}

impl fmt::Display for CamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CamError::InvalidParameters { reason } => {
                write!(f, "invalid CAM parameters: {reason}")
            }
            CamError::UnknownFace { face_id } => {
                write!(f, "CAM target face `{face_id}` does not exist on body")
            }
            CamError::UnknownEdge { edge_id } => {
                write!(f, "CAM target edge `{edge_id}` does not exist on body")
            }
            CamError::InaccessibleFeature {
                operation,
                face_id,
                reason,
            } => match face_id {
                Some(fid) => write!(f, "CAM `{operation}` cannot access face `{fid}`: {reason}"),
                None => write!(f, "CAM `{operation}` feature inaccessible: {reason}"),
            },
            CamError::GougeDetected {
                operation,
                move_index,
                face_id,
                penetration_mm,
            } => write!(
                f,
                "CAM `{operation}` gouge detected at move {move_index} against face `{face_id}` (penetration {penetration_mm:.4} mm)"
            ),
            CamError::UnsupportedGeometry { reason } => {
                write!(f, "unsupported CAM geometry: {reason}")
            }
        }
    }
}

impl std::error::Error for CamError {}

/// Request payload for [`generate_toolpath`].
#[derive(Clone, Debug, PartialEq)]
pub struct CamRequest {
    pub id: String,
    pub name: String,
    pub body_id: String,
    pub tool: ToolSpec,
    pub operation: CamOperation,
    pub unit: Unit,
    pub safe_z_mm: f64,
    pub gouge_tolerance_mm: f64,
}

/// Generate a deterministic, B-Rep gouge-checked cutter-location [`Toolpath`] on `body`.
pub fn generate_toolpath(body: &Body, request: &CamRequest) -> Result<Toolpath, CamError> {
    if body.kind != BodyKind::Solid || body.shells.is_empty() {
        return Err(CamError::UnsupportedGeometry {
            reason: format!(
                "CAM toolpath generation requires a closed solid body (got {:?})",
                body.kind
            ),
        });
    }
    if !request.safe_z_mm.is_finite() || request.safe_z_mm <= 0.0 {
        return Err(CamError::InvalidParameters {
            reason: format!(
                "`safe_z_mm` must be finite and > 0 (got {})",
                request.safe_z_mm
            ),
        });
    }
    if !request.gouge_tolerance_mm.is_finite() || request.gouge_tolerance_mm <= 0.0 {
        return Err(CamError::InvalidParameters {
            reason: format!(
                "`gouge_tolerance_mm` must be finite and > 0 (got {})",
                request.gouge_tolerance_mm
            ),
        });
    }
    request
        .operation
        .validate(&request.tool)
        .map_err(|reason| CamError::InvalidParameters { reason })?;

    generate_operation_toolpath(body, request, &request.operation)
}

pub(crate) fn generate_operation_toolpath(
    body: &Body,
    request: &CamRequest,
    operation: &CamOperation,
) -> Result<Toolpath, CamError> {
    match operation {
        CamOperation::Facing {
            stock_z_top_mm,
            target_z_mm,
            stepover_mm,
            axial_depth_mm,
        } => {
            let moves = ops25d::generate_facing(
                body,
                &request.tool,
                *stock_z_top_mm,
                *target_z_mm,
                *stepover_mm,
                *axial_depth_mm,
                request.safe_z_mm,
            )?;
            finalize_and_verify(body, request, moves, None, None)
        }
        CamOperation::Pocket25D {
            floor_face_id,
            stepover_mm,
            axial_depth_mm,
            finish_allowance_mm,
        } => {
            let moves = ops25d::generate_pocket_25d(
                body,
                &request.tool,
                FaceId::new(*floor_face_id),
                *stepover_mm,
                *axial_depth_mm,
                *finish_allowance_mm,
                request.safe_z_mm,
                request.gouge_tolerance_mm,
            )?;
            finalize_and_verify(body, request, moves, None, None)
        }
        CamOperation::Contour25D {
            profile_face_id,
            edge_ids,
            depth_mm,
            axial_depth_mm,
            climb,
        } => {
            let moves = ops25d::generate_contour_25d(
                body,
                &request.tool,
                profile_face_id.map(FaceId::new),
                edge_ids,
                *depth_mm,
                *axial_depth_mm,
                *climb,
                request.safe_z_mm,
            )?;
            finalize_and_verify(body, request, moves, None, None)
        }
        CamOperation::DrillCycle {
            hole_face_ids,
            peck_depth_mm,
            retract_z_mm,
        } => {
            let moves = ops25d::generate_drill_cycle(
                body,
                &request.tool,
                hole_face_ids,
                *peck_depth_mm,
                *retract_z_mm,
                request.safe_z_mm,
                request.gouge_tolerance_mm,
            )?;
            finalize_and_verify(body, request, moves, None, None)
        }
        CamOperation::BallEnd3Axis {
            target_face_ids,
            target_scallop_mm,
            step_along_mm,
        } => {
            let (moves, metrics) = ball_end::generate_ball_end_3axis(
                body,
                &request.tool,
                target_face_ids,
                *target_scallop_mm,
                *step_along_mm,
                request.safe_z_mm,
                request.gouge_tolerance_mm,
            )?;
            finalize_and_verify(body, request, moves, Some(metrics), None)
        }
        CamOperation::Indexed5Axis {
            work_plane,
            rotary_axes,
            sub_operation,
        } => indexed5::generate_indexed_5axis(
            body,
            request,
            *work_plane,
            *rotary_axes,
            sub_operation,
        ),
    }
}

/// Independently verify an existing [`Toolpath`] against live B-Rep `body` geometry.
///
/// For indexed 5-axis toolpaths containing [`ToolpathMove::IndexWorkPlane`], verifies every move
/// segment against the **actual emitted** `G68.2` `(origin, I, J, K)` work-plane transform AND
/// checks both alignment and gouge clearance of the emitted `G00 A/B/C` rotary angles.
pub fn verify_toolpath(
    body: &Body,
    toolpath: &Toolpath,
    gouge_tolerance_mm: f64,
) -> Result<CamVerificationSummary, CamError> {
    if !gouge_tolerance_mm.is_finite() || gouge_tolerance_mm <= 0.0 {
        return Err(CamError::InvalidParameters {
            reason: format!(
                "`gouge_tolerance_mm` must be finite and > 0 (got {gouge_tolerance_mm})"
            ),
        });
    }
    toolpath
        .tool
        .validate()
        .map_err(|reason| CamError::InvalidParameters { reason })?;

    let op_label = toolpath.operation.kind_label();
    let has_index_moves = toolpath
        .moves
        .iter()
        .any(|mv| matches!(mv, ToolpathMove::IndexWorkPlane { .. }));

    let (max_gouge_mm, rotary) = if has_index_moves {
        let mut max_gouge = 0.0_f64;
        let mut last_rotary = toolpath.verification.indexed_rotary_deg;
        let mut active_index: Option<(cadio_model::RotaryAngles, [f64; 3], [f64; 3])> = None;
        let mut seg_start = 0usize;

        let mut verify_segment = |idx_state: Option<(
            cadio_model::RotaryAngles,
            [f64; 3],
            [f64; 3],
        )>,
                                  start: usize,
                                  end: usize|
         -> Result<(), CamError> {
            if start >= end {
                return Ok(());
            }
            let slice = &toolpath.moves[start..end];
            let map_err = |err: CamError| match err {
                CamError::GougeDetected {
                    operation,
                    move_index,
                    face_id,
                    penetration_mm,
                } => CamError::GougeDetected {
                    operation,
                    move_index: start + move_index,
                    face_id,
                    penetration_mm,
                },
                other => other,
            };
            match idx_state {
                None => {
                    let checker = BRepGougeChecker::build(body)?;
                    let rep = checker
                        .check_moves(op_label, &toolpath.tool, slice, gouge_tolerance_mm)
                        .map_err(map_err)?;
                    max_gouge = max_gouge.max(rep.max_gouge_mm);
                }
                Some((rot, origin, euler_deg)) => {
                    // 1. Verify against the exact emitted `G68.2` `(origin, I, J, K)` frame.
                    let euler_body = indexed5::transform_body_to_zxz_euler(body, origin, euler_deg);
                    let euler_checker = BRepGougeChecker::build(&euler_body)?;
                    let rep = euler_checker
                        .check_moves(op_label, &toolpath.tool, slice, gouge_tolerance_mm)
                        .map_err(map_err)?;
                    max_gouge = max_gouge.max(rep.max_gouge_mm);

                    // 2. Also verify the emitted `G00 A/B/C` rotary angles against both
                    //    spindle-axis consistency with `G68.2` and exact B-Rep clearance.
                    if let Some(n_rot) = indexed5::rotary_spindle_normal(rot) {
                        let euler_plane = indexed5::plane_from_zxz_euler(origin, euler_deg);
                        let angle_err_rad = n_rot.dot(euler_plane.normal).clamp(-1.0, 1.0).acos();
                        if angle_err_rad > 1e-10 {
                            let lever_mm = segment_max_lever_mm(origin, slice, &toolpath.tool);
                            let rotary_disp_mm = lever_mm * angle_err_rad;
                            if rotary_disp_mm > gouge_tolerance_mm {
                                return Err(CamError::InvalidParameters {
                                    reason: format!(
                                        "emitted rotary angles ({rot:?}) diverge from G68.2 work plane by {:.6} deg ({rotary_disp_mm:.5} mm > {gouge_tolerance_mm:.5} mm tolerance across {lever_mm:.1} mm extent)",
                                        angle_err_rad.to_degrees()
                                    ),
                                });
                            }
                            if let Some(rot_plane) =
                                indexed5::rotary_work_plane(origin, euler_deg, rot)
                            {
                                let rot_body =
                                    indexed5::transform_body_to_work_plane(body, rot_plane);
                                let rot_checker = BRepGougeChecker::build(&rot_body)?;
                                let rot_rep = rot_checker
                                    .check_moves(
                                        op_label,
                                        &toolpath.tool,
                                        slice,
                                        gouge_tolerance_mm,
                                    )
                                    .map_err(map_err)?;
                                max_gouge = max_gouge.max(rot_rep.max_gouge_mm);
                            }
                        }
                    }
                }
            }
            Ok(())
        };

        for (i, mv) in toolpath.moves.iter().enumerate() {
            if let ToolpathMove::IndexWorkPlane {
                rotary,
                origin,
                euler_deg,
            } = *mv
            {
                verify_segment(active_index, seg_start, i)?;
                active_index = Some((rotary, origin, euler_deg));
                last_rotary = Some(rotary);
                seg_start = i + 1;
            }
        }
        verify_segment(active_index, seg_start, toolpath.moves.len())?;
        (max_gouge, last_rotary)
    } else {
        let (check_body, rotary) = match &toolpath.operation {
            CamOperation::Indexed5Axis {
                work_plane,
                rotary_axes,
                ..
            } => {
                let plane = work_plane
                    .to_plane()
                    .map_err(|reason| CamError::InvalidParameters { reason })?;
                let (rot, _) = indexed5::compute_indexed_rotary(plane, *rotary_axes);
                (
                    indexed5::transform_body_to_work_plane(body, plane),
                    Some(rot),
                )
            }
            _ => (body.clone(), toolpath.verification.indexed_rotary_deg),
        };
        let checker = BRepGougeChecker::build(&check_body)?;
        let report = checker.check_moves(
            op_label,
            &toolpath.tool,
            &toolpath.moves,
            gouge_tolerance_mm,
        )?;
        (report.max_gouge_mm, rotary)
    };

    let (cutting_move_count, total_cutting_length_mm, estimated_cycle_time_sec) =
        compute_motion_stats(&toolpath.moves, &toolpath.tool);

    Ok(CamVerificationSummary {
        gouge_count: 0,
        max_gouge_mm,
        gouge_tolerance_mm,
        max_measured_scallop_mm: toolpath.verification.max_measured_scallop_mm,
        target_scallop_mm: toolpath.verification.target_scallop_mm,
        computed_stepover_mm: toolpath.verification.computed_stepover_mm,
        cutting_move_count,
        total_cutting_length_mm,
        estimated_cycle_time_sec,
        indexed_rotary_deg: rotary,
    })
}

fn segment_max_lever_mm(origin: [f64; 3], moves: &[ToolpathMove], tool: &ToolSpec) -> f64 {
    let tool_r = tool.radius_mm();
    let flute = tool.flute_length_mm;
    let norm3 = |p: [f64; 3]| (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    let mut lever = norm3(origin);
    let mut prev: Option<[f64; 3]> = None;
    for mv in moves {
        match *mv {
            ToolpathMove::Rapid { to } | ToolpathMove::Linear { to, .. } => {
                lever = lever
                    .max(norm3(to) + tool_r)
                    .max(norm3([to[0], to[1], to[2] + flute]) + tool_r);
                prev = Some(to);
            }
            ToolpathMove::Arc {
                to,
                center_offset_ij,
                ..
            } => {
                let start = prev.unwrap_or(to);
                let cx = start[0] + center_offset_ij[0];
                let cy = start[1] + center_offset_ij[1];
                let arc_r = center_offset_ij[0].hypot(center_offset_ij[1]);
                let xy_max = cx.hypot(cy) + arc_r + tool_r;
                let z_max = start[2]
                    .abs()
                    .max(to[2].abs())
                    .max((start[2] + flute).abs())
                    .max((to[2] + flute).abs());
                lever = lever.max(xy_max.hypot(z_max));
                prev = Some(to);
            }
            ToolpathMove::Drill {
                xy,
                z_bottom,
                r_plane,
                ..
            } => {
                let z_max = z_bottom.abs().max(r_plane.abs());
                lever = lever.max(xy[0].hypot(xy[1]).hypot(z_max) + tool_r);
                prev = Some([xy[0], xy[1], r_plane]);
            }
            ToolpathMove::IndexWorkPlane { .. } => {
                prev = None;
            }
        }
    }
    lever
}

pub(crate) fn finalize_and_verify(
    body: &Body,
    request: &CamRequest,
    moves: Vec<ToolpathMove>,
    scallop: Option<BallEndScallopMetrics>,
    rotary: Option<cadio_model::RotaryAngles>,
) -> Result<Toolpath, CamError> {
    let checker = BRepGougeChecker::build(body)?;
    let report = checker.check_moves(
        request.operation.kind_label(),
        &request.tool,
        &moves,
        request.gouge_tolerance_mm,
    )?;

    if let Some(m) = &scallop
        && m.max_measured_scallop_mm > m.target_scallop_mm + 1e-6
    {
        return Err(CamError::InvalidParameters {
            reason: format!(
                "BallEnd3Axis measured scallop {:.5} mm exceeded target {:.5} mm",
                m.max_measured_scallop_mm, m.target_scallop_mm
            ),
        });
    }

    let (cutting_move_count, total_cutting_length_mm, estimated_cycle_time_sec) =
        compute_motion_stats(&moves, &request.tool);

    let verification = CamVerificationSummary {
        gouge_count: report.gouge_count,
        max_gouge_mm: report.max_gouge_mm,
        gouge_tolerance_mm: request.gouge_tolerance_mm,
        max_measured_scallop_mm: scallop.map(|m| m.max_measured_scallop_mm),
        target_scallop_mm: scallop.map(|m| m.target_scallop_mm),
        computed_stepover_mm: scallop.map(|m| m.computed_stepover_mm),
        cutting_move_count,
        total_cutting_length_mm,
        estimated_cycle_time_sec,
        indexed_rotary_deg: rotary,
    };

    Ok(Toolpath {
        id: request.id.clone(),
        name: request.name.clone(),
        body_id: request.body_id.clone(),
        tool: request.tool.clone(),
        operation: request.operation.clone(),
        unit: CamUnit::from(request.unit),
        safe_z_mm: request.safe_z_mm,
        gouge_tolerance_mm: request.gouge_tolerance_mm,
        moves,
        verification,
    })
}

pub(crate) fn compute_motion_stats(moves: &[ToolpathMove], tool: &ToolSpec) -> (usize, f64, f64) {
    let mut cutting_moves = 0usize;
    let mut total_cut_len = 0.0_f64;
    let mut total_sec = 0.0_f64;
    let rapid_feed_mm_min = 6_000.0_f64;
    let mut pos: Option<[f64; 3]> = None;

    for mv in moves {
        match mv {
            ToolpathMove::Rapid { to } => {
                if let Some(prev) = pos {
                    let dist = dist3(prev, *to);
                    total_sec += dist / (rapid_feed_mm_min / 60.0);
                }
                pos = Some(*to);
            }
            ToolpathMove::Linear { to, feed_mm_min } => {
                cutting_moves += 1;
                if let Some(prev) = pos {
                    let dist = dist3(prev, *to);
                    total_cut_len += dist;
                    total_sec += dist / (feed_mm_min.max(1e-6) / 60.0);
                }
                pos = Some(*to);
            }
            ToolpathMove::Arc {
                to,
                center_offset_ij,
                clockwise,
                feed_mm_min,
            } => {
                cutting_moves += 1;
                if let Some(prev) = pos {
                    let r = center_offset_ij[0].hypot(center_offset_ij[1]);
                    let len = if r > 1e-9 {
                        let cx = prev[0] + center_offset_ij[0];
                        let cy = prev[1] + center_offset_ij[1];
                        let a0 = (prev[1] - cy).atan2(prev[0] - cx);
                        let a1 = (to[1] - cy).atan2(to[0] - cx);
                        let mut da = if *clockwise { a0 - a1 } else { a1 - a0 };
                        while da <= 1e-9 {
                            da += std::f64::consts::TAU;
                        }
                        let arc_xy = r * da;
                        arc_xy.hypot(to[2] - prev[2])
                    } else {
                        dist3(prev, *to)
                    };
                    total_cut_len += len;
                    total_sec += len / (feed_mm_min.max(1e-6) / 60.0);
                }
                pos = Some(*to);
            }
            ToolpathMove::Drill {
                xy,
                z_bottom,
                r_plane,
                feed_mm_min,
                ..
            } => {
                cutting_moves += 1;
                let depth = (r_plane - z_bottom).abs();
                total_cut_len += depth;
                total_sec += depth / (feed_mm_min.max(1e-6) / 60.0);
                total_sec += depth / (rapid_feed_mm_min / 60.0);
                pos = Some([xy[0], xy[1], *r_plane]);
            }
            ToolpathMove::IndexWorkPlane { .. } => {
                // Fixed rotary indexing time estimate (1.5 s per table/head index).
                total_sec += 1.5;
                let _ = tool;
            }
        }
    }
    (cutting_moves, total_cut_len, total_sec)
}

#[inline]
pub(crate) fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let dz = b[2] - a[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Find a face on `body` by [`FaceId`].
pub(crate) fn find_face(body: &Body, face_id: FaceId) -> Result<&Face, CamError> {
    body.shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .find(|f| f.face_id() == face_id)
        .ok_or(CamError::UnknownFace { face_id })
}

/// Retrieve a face's underlying [`SurfaceDef`].
pub(crate) fn face_surface<'a>(body: &'a Body, face: &Face) -> Result<&'a SurfaceDef, CamError> {
    body.surfaces
        .get(face.surface.0)
        .ok_or_else(|| CamError::UnsupportedGeometry {
            reason: format!(
                "face `{}` references missing surface index {}",
                face.face_id(),
                face.surface.0
            ),
        })
}

/// Conservative world AABB of `body` including vertices, exact B-Rep edge curves, and curved face
/// interiors (tessellated faces expanded by per-face sagitta bounds plus trimmed interior UV grids
/// for NURBS/freeform surfaces).
pub(crate) fn body_aabb(body: &Body) -> Result<Aabb3, CamError> {
    use crate::surface_eval::SurfaceEval;

    let mut bounds: Option<Aabb3> = None;
    let mut include_aabb = |b: Aabb3| {
        bounds = Some(match bounds {
            None => b,
            Some(acc) => acc.union(b),
        });
    };

    for v in &body.vertices {
        include_aabb(Aabb3::new(v.point, v.point));
    }
    for edge in &body.edges {
        if let Some(curve) = body.curves.get(edge.curve.0) {
            let n = match curve {
                CurveDef::Line { .. } => 2,
                _ => 24,
            };
            for i in 0..=n {
                let t = i as f64 / n as f64;
                let p = curve.point_at(t);
                include_aabb(Aabb3::new(p, p));
            }
        }
    }

    // Include every trimmed face interior (tessellated triangles + conservative per-face sagitta
    // bound on curved surfaces) so domed NURBS, spheres, cylinders, tori, and cones never
    // under-bound machining clearance heights (`clear_z`).
    if let Ok(face_meshes) = crate::tessellate::tessellate_faces(body, body.tolerance) {
        let linear_tol = body.tolerance.linear().max(1e-7);
        let mut face_mesh_map: std::collections::BTreeMap<
            FaceId,
            Vec<crate::tessellate::Triangle>,
        > = std::collections::BTreeMap::new();
        for (entity_id, tris) in face_meshes {
            face_mesh_map.insert(FaceId::from_entity(entity_id), tris);
        }
        for shell in &body.shells {
            for face in &shell.faces {
                let fid = face.face_id();
                let Some(surface) = body.surfaces.get(face.surface.0) else {
                    continue;
                };
                if let Some(face_tris) = face_mesh_map.get(&fid) {
                    let mut tri_bounds: Option<Aabb3> = None;
                    for tri in face_tris {
                        if let Some(ta) = Aabb3::from_points([tri.a, tri.b, tri.c]) {
                            tri_bounds = Some(match tri_bounds {
                                None => ta,
                                Some(acc) => acc.union(ta),
                            });
                        }
                    }
                    if let Some(tb) = tri_bounds {
                        let expanded = if matches!(surface, SurfaceDef::Plane { .. }) {
                            tb
                        } else {
                            let sagitta = gouge::estimate_curved_sagitta_from_triangles(
                                surface, face_tris, linear_tol,
                            );
                            tb.expanded(sagitta)
                        };
                        include_aabb(expanded);
                    }
                }
                if matches!(
                    surface,
                    SurfaceDef::Nurbs(_)
                        | SurfaceDef::Offset { .. }
                        | SurfaceDef::Revolution { .. }
                        | SurfaceDef::Extrusion { .. }
                ) && let Some(trim) =
                    crate::classify::PreparedFaceTrim::new(body, face, body.tolerance)
                {
                    let ((u0, u1), (v0, v1)) = trim.range();
                    for iu in 0..=8 {
                        let u = u0 + (u1 - u0) * (iu as f64 / 8.0);
                        for iv in 0..=8 {
                            let v = v0 + (v1 - v0) * (iv as f64 / 8.0);
                            if trim.contains_uv((u, v)) {
                                let p = surface.eval(u, v).point;
                                include_aabb(Aabb3::new(p, p));
                            }
                        }
                    }
                }
            }
        }
    }

    bounds.ok_or_else(|| CamError::UnsupportedGeometry {
        reason: "body contains no valid geometric coordinates".to_owned(),
    })
}

/// Sample an exact B-Rep [`Loop`] into an ordered closed 3D polygon without duplicate consecutive points.
pub(crate) fn sample_loop_3d(body: &Body, loop_: &Loop) -> Result<Vec<Point3>, CamError> {
    let mut pts: Vec<Point3> = Vec::new();
    for coedge in &loop_.coedges {
        let edge = body.edge(coedge.edge).ok_or(CamError::UnknownEdge {
            edge_id: coedge.edge_id(),
        })?;
        let curve = body
            .curves
            .get(edge.curve.0)
            .ok_or_else(|| CamError::UnsupportedGeometry {
                reason: format!("edge `{}` missing curve definition", edge.edge_id()),
            })?;
        let samples = match curve {
            CurveDef::Line { .. } => 1usize,
            CurveDef::Circle { span, .. } | CurveDef::Ellipse { span, .. } => {
                ((span.abs() / (std::f64::consts::PI / 16.0)).ceil() as usize).clamp(8, 64)
            }
            _ => 24usize,
        };
        for i in 0..samples {
            let raw_t = i as f64 / samples as f64;
            let t = match coedge.sense {
                Sense::Forward => raw_t,
                Sense::Reversed => 1.0 - raw_t,
            };
            let p = curve.point_at(t);
            if pts.last().is_none_or(|prev| prev.distance(p) > 1e-7) {
                pts.push(p);
            }
        }
    }
    if pts.len() >= 2
        && let (Some(first), Some(last)) = (pts.first(), pts.last())
        && first.distance(*last) <= 1e-7
    {
        pts.pop();
    }
    if pts.len() < 3 {
        return Err(CamError::UnsupportedGeometry {
            reason: "face boundary loop has fewer than 3 distinct points".to_owned(),
        });
    }
    Ok(pts)
}

/// Outward unit normal of a planar face respecting `face.sense`.
pub(crate) fn face_outward_normal(surface: &SurfaceDef, sense: Sense) -> Option<Vector3> {
    let SurfaceDef::Plane { normal, .. } = surface else {
        return None;
    };
    let n = normal.normalized()?;
    Some(match sense {
        Sense::Forward => n,
        Sense::Reversed => n * -1.0,
    })
}

/// Uniformly scale all geometric coordinates, lengths, radii, face domains, and pcurves of `body`
/// by positive `scale` (preserving every topological `EntityId`, face sense, and curve/surface type).
///
/// Used to normalize non-millimetre document bodies (`Unit::Inch`, `Unit::Centimetre`,
/// `Unit::Metre`) into exact millimetre coordinates before CAM generation and re-verification.
pub fn scale_body_uniform(body: &Body, scale: f64) -> Body {
    if !scale.is_finite() || scale <= 0.0 || (scale - 1.0).abs() <= 1e-12 {
        return body.clone();
    }
    let scale_pt = |p: Point3| Point3::new(p.x * scale, p.y * scale, p.z * scale);

    let vertices = body
        .vertices
        .iter()
        .map(|v| cadio_model::Vertex {
            point: scale_pt(v.point),
            ..v.clone()
        })
        .collect();

    let surfaces: Vec<SurfaceDef> = body
        .surfaces
        .iter()
        .map(|s| scale_surface_uniform(s, scale))
        .collect();

    let curves: Vec<CurveDef> = body
        .curves
        .iter()
        .map(|c| scale_curve_uniform(c, scale))
        .collect();

    let shells = body
        .shells
        .iter()
        .map(|shell| cadio_model::Shell {
            boundary: shell.boundary,
            faces: shell
                .faces
                .iter()
                .map(|face| {
                    let (su, sv) = body
                        .surfaces
                        .get(face.surface.0)
                        .map_or((1.0, 1.0), |s| surface_param_scales(s, scale));
                    let domain = face.domain.map(|d| cadio_model::Domain {
                        u0: d.u0 * su,
                        u1: d.u1 * su,
                        v0: d.v0 * sv,
                        v1: d.v1 * sv,
                    });
                    let loops = face
                        .loops
                        .iter()
                        .map(|lp| Loop {
                            coedges: lp
                                .coedges
                                .iter()
                                .map(|co| cadio_model::Coedge {
                                    edge: co.edge,
                                    sense: co.sense,
                                    pcurve: co.pcurve.as_ref().map(|pc| scale_pcurve(pc, su, sv)),
                                })
                                .collect(),
                            split: lp.split,
                            internal: lp.internal,
                        })
                        .collect();
                    Face {
                        id: face.id,
                        surface: face.surface,
                        sense: face.sense,
                        loops,
                        domain,
                        tolerance: face.tolerance,
                    }
                })
                .collect(),
        })
        .collect();

    let sweep = body.sweep.map(|sw| cadio_model::Sweep {
        plane: cadio_model::Plane {
            origin: scale_pt(sw.plane.origin),
            ..sw.plane
        },
        below: sw.below * scale,
        above: sw.above * scale,
    });

    Body {
        id: body.id,
        kind: body.kind,
        tolerance: body.tolerance,
        vertices,
        surfaces,
        curves,
        edges: body.edges.clone(),
        shells,
        sweep,
    }
}

fn surface_param_scales(surface: &SurfaceDef, scale: f64) -> (f64, f64) {
    match surface {
        SurfaceDef::Plane { .. } => (scale, scale),
        SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } | SurfaceDef::Extrusion { .. } => {
            (1.0, scale)
        }
        SurfaceDef::Sphere { .. }
        | SurfaceDef::Torus { .. }
        | SurfaceDef::Revolution { .. }
        | SurfaceDef::Nurbs(_) => (1.0, 1.0),
        SurfaceDef::Offset { base, .. } => surface_param_scales(base, scale),
    }
}

fn scale_curve_uniform(curve: &CurveDef, scale: f64) -> CurveDef {
    let sp = |p: Point3| Point3::new(p.x * scale, p.y * scale, p.z * scale);
    match curve {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => CurveDef::Line {
            origin: sp(*origin),
            direction: *direction,
            length: *length * scale,
        },
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => CurveDef::Circle {
            centre: sp(*centre),
            normal: *normal,
            radius: *radius * scale,
            start: *start,
            span: *span,
        },
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => CurveDef::Ellipse {
            centre: sp(*centre),
            normal: *normal,
            x_axis: *x_axis,
            major: *major * scale,
            minor: *minor * scale,
            start: *start,
            span: *span,
        },
        CurveDef::CylinderSeam {
            first_origin,
            first_axis,
            second_origin,
            second_axis,
            radius,
            branch,
            start,
            span,
        } => CurveDef::CylinderSeam {
            first_origin: sp(*first_origin),
            first_axis: *first_axis,
            second_origin: sp(*second_origin),
            second_axis: *second_axis,
            radius: *radius * scale,
            branch: *branch,
            start: *start,
            span: *span,
        },
        CurveDef::Nurbs(c) => CurveDef::Nurbs(cadio_model::NurbsCurve {
            control: c.control.iter().map(|&p| sp(p)).collect(),
            ..c.clone()
        }),
    }
}

fn scale_surface_uniform(surface: &SurfaceDef, scale: f64) -> SurfaceDef {
    let sp = |p: Point3| Point3::new(p.x * scale, p.y * scale, p.z * scale);
    match surface {
        SurfaceDef::Plane { origin, normal } => SurfaceDef::Plane {
            origin: sp(*origin),
            normal: *normal,
        },
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => SurfaceDef::Cylinder {
            origin: sp(*origin),
            axis: *axis,
            radius: *radius * scale,
        },
        SurfaceDef::Cone { apex, axis, slope } => SurfaceDef::Cone {
            apex: sp(*apex),
            axis: *axis,
            slope: *slope,
        },
        SurfaceDef::Sphere { centre, radius } => SurfaceDef::Sphere {
            centre: sp(*centre),
            radius: *radius * scale,
        },
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => SurfaceDef::Torus {
            centre: sp(*centre),
            axis: *axis,
            major_radius: *major_radius * scale,
            minor_radius: *minor_radius * scale,
        },
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => SurfaceDef::Extrusion {
            generator: Box::new(scale_curve_uniform(generator, scale)),
            direction: *direction,
        },
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => SurfaceDef::Revolution {
            axis_origin: sp(*axis_origin),
            axis_dir: *axis_dir,
            generator: Box::new(scale_curve_uniform(generator, scale)),
        },
        SurfaceDef::Nurbs(n) => SurfaceDef::Nurbs(Box::new(cadio_model::NurbsSurface {
            control: n
                .control
                .iter()
                .map(|row| row.iter().map(|&p| sp(p)).collect())
                .collect(),
            ..(**n).clone()
        })),
        SurfaceDef::Offset { base, distance } => SurfaceDef::Offset {
            base: Box::new(scale_surface_uniform(base, scale)),
            distance: *distance * scale,
        },
    }
}

fn scale_pcurve(pc: &cadio_model::PCurve, su: f64, sv: f64) -> cadio_model::PCurve {
    let sp2 = |p: cadio_model::Point2| cadio_model::Point2::new(p.x * su, p.y * sv);
    match pc {
        cadio_model::PCurve::Line2 { from, to } => cadio_model::PCurve::Line2 {
            from: sp2(*from),
            to: sp2(*to),
        },
        cadio_model::PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => {
            if (su - sv).abs() <= 1e-12 {
                cadio_model::PCurve::Circle2 {
                    centre: sp2(*centre),
                    radius: *radius * su,
                    start: *start,
                    span: *span,
                }
            } else {
                cadio_model::PCurve::Ellipse2 {
                    centre: sp2(*centre),
                    x_axis: cadio_model::Vector2::new(1.0, 0.0),
                    major: *radius * su,
                    minor: *radius * sv,
                    start: *start,
                    span: *span,
                }
            }
        }
        cadio_model::PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => cadio_model::PCurve::Ellipse2 {
            centre: sp2(*centre),
            x_axis: *x_axis,
            major: *major * su,
            minor: *minor * sv,
            start: *start,
            span: *span,
        },
        cadio_model::PCurve::Nurbs2(c) => cadio_model::PCurve::Nurbs2(cadio_model::NurbsCurve2 {
            control: c.control.iter().map(|&p| sp2(p)).collect(),
            ..c.clone()
        }),
    }
}
