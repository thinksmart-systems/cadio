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
pub use indexed5::{compute_indexed_rotary, transform_body_to_work_plane};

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
        toolpath.operation.kind_label(),
        &toolpath.tool,
        &toolpath.moves,
        gouge_tolerance_mm,
    )?;

    let (cutting_move_count, total_cutting_length_mm, estimated_cycle_time_sec) =
        compute_motion_stats(&toolpath.moves, &toolpath.tool);

    Ok(CamVerificationSummary {
        gouge_count: report.gouge_count,
        max_gouge_mm: report.max_gouge_mm,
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

/// Exact world AABB of `body` sampled from vertices and exact B-Rep edge curves.
pub(crate) fn body_aabb(body: &Body) -> Result<Aabb3, CamError> {
    let mut pts = Vec::new();
    for v in &body.vertices {
        pts.push(v.point);
    }
    for edge in &body.edges {
        if let Some(curve) = body.curves.get(edge.curve.0) {
            let n = match curve {
                CurveDef::Line { .. } => 2,
                _ => 24,
            };
            for i in 0..=n {
                let t = i as f64 / n as f64;
                pts.push(curve.point_at(t));
            }
        }
    }
    Aabb3::from_points(pts).ok_or_else(|| CamError::UnsupportedGeometry {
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
