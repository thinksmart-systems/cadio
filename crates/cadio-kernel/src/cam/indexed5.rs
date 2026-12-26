//! 3+2 indexed 5-axis work-plane positioning (`Indexed5Axis`).
//!
//! Solves exact machine rotary angles (`AB` or `BC`) and ISO 6983 `G68.2` ZXZ Euler angles
//! `(I, J, K)` aligning the spindle `+Z` axis with `work_plane.normal`, transforms the exact B-Rep
//! `Body` into the tilted local machining frame, generates and gouge-checks the sub-operation in
//! local coordinates, and emits [`ToolpathMove::IndexWorkPlane`].

use cadio_model::{
    Axis, Body, CamOperation, CamWorkPlane, Plane, RotaryAngles, RotaryConvention, Toolpath,
    ToolpathMove, Vector3,
};

use super::{CamError, CamRequest, finalize_and_verify, generate_operation_toolpath};

/// Compute exact rotary machine angles (`AB` or `BC`) and ZXZ Euler angles `(I, J, K)` in degrees
/// aligning spindle `+Z` with `plane.normal` and local axes with `(plane.x_axis, plane.y_axis)`.
pub fn compute_indexed_rotary(
    plane: Plane,
    convention: RotaryConvention,
) -> (RotaryAngles, [f64; 3]) {
    let n = plane
        .normal
        .normalized()
        .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let x = plane
        .x_axis
        .normalized()
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
    let y = n
        .cross(x)
        .normalized()
        .unwrap_or(Vector3::new(0.0, 1.0, 0.0));

    let rotary = match convention {
        RotaryConvention::Ab => {
            // R_x(A) * R_y(B) * (0, 0, 1) = (sin B, -sin A cos B, cos A cos B)
            let b_rad = n.x.clamp(-1.0, 1.0).asin();
            let a_rad = (-n.y).atan2(n.z);
            RotaryAngles {
                a_deg: Some(clean_zero(a_rad.to_degrees())),
                b_deg: Some(clean_zero(b_rad.to_degrees())),
                c_deg: None,
            }
        }
        RotaryConvention::Bc => {
            // R_z(C) * R_y(B) * (0, 0, 1) = (cos C sin B, sin C sin B, cos B)
            let b_rad = n.z.clamp(-1.0, 1.0).acos();
            let c_rad = if b_rad.sin().abs() > 1e-12 {
                n.y.atan2(n.x)
            } else {
                0.0
            };
            RotaryAngles {
                a_deg: None,
                b_deg: Some(clean_zero(b_rad.to_degrees())),
                c_deg: Some(clean_zero(c_rad.to_degrees())),
            }
        }
    };

    // ZXZ intrinsic Euler angles `(I, J, K)` for `G68.2`: R = R_z(I) * R_x(J) * R_z(K).
    // Columns of R are `[x, y, n]`.
    let j_rad = n.z.clamp(-1.0, 1.0).acos();
    let (i_rad, k_rad) = if j_rad.sin().abs() > 1e-10 {
        let i = n.x.atan2(-n.y);
        let k = x.z.atan2(y.z);
        (i, k)
    } else if n.z >= 0.0 {
        (x.y.atan2(x.x), 0.0)
    } else {
        // For j_rad == PI, R_z(I) * R_x(PI) * R_z(0) has first column [cos I, sin I, 0]^T.
        (x.y.atan2(x.x), 0.0)
    };

    let euler_deg = [
        clean_zero(i_rad.to_degrees()),
        clean_zero(j_rad.to_degrees()),
        clean_zero(k_rad.to_degrees()),
    ];

    (rotary, euler_deg)
}

/// Apply the exact inverse rigid transform of `plane` to `body`, placing `plane.origin` at the
/// origin and `plane.(x_axis, y_axis, normal)` onto world `(X, Y, Z)` while preserving every ID.
pub fn transform_body_to_work_plane(body: &Body, plane: Plane) -> Body {
    let (_, [i_deg, j_deg, k_deg]) = compute_indexed_rotary(plane, RotaryConvention::Ab);
    let mut out = body.translated([-plane.origin.x, -plane.origin.y, -plane.origin.z]);
    if i_deg.abs() > 1e-11 {
        out = out.rotated_about(Axis::Z, -i_deg);
    }
    if j_deg.abs() > 1e-11 {
        out = out.rotated_about(Axis::X, -j_deg);
    }
    if k_deg.abs() > 1e-11 {
        out = out.rotated_about(Axis::Z, -k_deg);
    }
    out
}

pub(crate) fn generate_indexed_5axis(
    body: &Body,
    request: &CamRequest,
    work_plane: CamWorkPlane,
    rotary_axes: RotaryConvention,
    sub_operation: &CamOperation,
) -> Result<Toolpath, CamError> {
    let plane = work_plane
        .to_plane()
        .map_err(|reason| CamError::InvalidParameters { reason })?;
    let (rotary, euler_deg) = compute_indexed_rotary(plane, rotary_axes);
    let local_body = transform_body_to_work_plane(body, plane);

    let sub_req = CamRequest {
        id: request.id.clone(),
        name: request.name.clone(),
        body_id: request.body_id.clone(),
        tool: request.tool.clone(),
        operation: sub_operation.clone(),
        unit: request.unit,
        safe_z_mm: request.safe_z_mm,
        gouge_tolerance_mm: request.gouge_tolerance_mm,
    };

    let sub_tp = generate_operation_toolpath(&local_body, &sub_req, sub_operation)?;
    let mut moves = Vec::with_capacity(sub_tp.moves.len() + 1);
    moves.push(ToolpathMove::IndexWorkPlane {
        rotary,
        origin: work_plane.origin,
        euler_deg,
    });
    moves.extend(sub_tp.moves);

    let scallop = match (
        sub_tp.verification.target_scallop_mm,
        sub_tp.verification.computed_stepover_mm,
        sub_tp.verification.max_measured_scallop_mm,
    ) {
        (Some(target), Some(stepover), Some(measured)) => Some(super::BallEndScallopMetrics {
            target_scallop_mm: target,
            computed_stepover_mm: stepover,
            max_measured_scallop_mm: measured,
        }),
        _ => None,
    };

    finalize_and_verify(&local_body, request, moves, scallop, Some(rotary))
}

#[inline]
fn clean_zero(v: f64) -> f64 {
    if v.abs() < 1e-11 { 0.0 } else { v }
}
