//! 3+2 indexed 5-axis work-plane positioning (`Indexed5Axis`).
//!
//! Solves exact machine rotary angles (`AB` or `BC`) and ISO 6983 `G68.2` ZXZ Euler angles
//! `(I, J, K)` aligning the spindle `+Z` axis with `work_plane.normal`, transforms the exact B-Rep
//! `Body` into the tilted local machining frame, generates and gouge-checks the sub-operation in
//! local coordinates, and emits [`ToolpathMove::IndexWorkPlane`].

use cadio_model::{
    Axis, Body, CamOperation, CamWorkPlane, Plane, Point3, RotaryAngles, RotaryConvention,
    Toolpath, ToolpathMove, Vector3,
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
            let b_rad = n.x.atan2(n.y.hypot(n.z));
            let a_rad = (-n.y).atan2(n.z);
            RotaryAngles {
                a_deg: Some(clean_zero(a_rad.to_degrees())),
                b_deg: Some(clean_zero(b_rad.to_degrees())),
                c_deg: None,
            }
        }
        RotaryConvention::Bc => {
            // R_z(C) * R_y(B) * (0, 0, 1) = (cos C sin B, sin C sin B, cos B)
            let b_rad = n.x.hypot(n.y).atan2(n.z);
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
    let j_rad = n.x.hypot(n.y).atan2(n.z);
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

/// Reconstruct the exact [`Plane`] defined by ISO 6983 `G68.2` `(origin, I, J, K)` ZXZ Euler angles
/// (`R = R_z(I) * R_x(J) * R_z(K)` with columns `[x_axis, y_axis, normal]`).
pub fn plane_from_zxz_euler(origin: [f64; 3], euler_deg: [f64; 3]) -> Plane {
    let (si, ci) = euler_deg[0].to_radians().sin_cos();
    let (sj, cj) = euler_deg[1].to_radians().sin_cos();
    let (sk, ck) = euler_deg[2].to_radians().sin_cos();
    let x_axis = Vector3::new(ci * ck - si * cj * sk, si * ck + ci * cj * sk, sj * sk);
    let normal = Vector3::new(si * sj, -ci * sj, cj);
    Plane::new(Point3::new(origin[0], origin[1], origin[2]), normal, x_axis)
}

/// Compute the world spindle `+Z` unit normal established by the emitted `G00 A/B/C` rotary block.
pub fn rotary_spindle_normal(rotary: RotaryAngles) -> Option<Vector3> {
    match (rotary.a_deg, rotary.b_deg, rotary.c_deg) {
        (Some(a), Some(b), None) => {
            let (sa, ca) = a.to_radians().sin_cos();
            let (sb, cb) = b.to_radians().sin_cos();
            Vector3::new(sb, -sa * cb, ca * cb).normalized()
        }
        (None, Some(b), Some(c)) => {
            let (sb, cb) = b.to_radians().sin_cos();
            let (sc, cc) = c.to_radians().sin_cos();
            Vector3::new(cc * sb, sc * sb, cb).normalized()
        }
        (Some(a), None, None) => {
            let (sa, ca) = a.to_radians().sin_cos();
            Vector3::new(0.0, -sa, ca).normalized()
        }
        (None, Some(b), None) => {
            let (sb, cb) = b.to_radians().sin_cos();
            Vector3::new(sb, 0.0, cb).normalized()
        }
        (None, None, Some(_)) => Some(Vector3::new(0.0, 0.0, 1.0)),
        (Some(a), None, Some(c)) => {
            // R_z(C) * R_x(A) * (0, 0, 1) = (sin C sin A, -cos C sin A, cos A)
            let (sa, ca) = a.to_radians().sin_cos();
            let (sc, cc) = c.to_radians().sin_cos();
            Vector3::new(sc * sa, -cc * sa, ca).normalized()
        }
        (Some(a), Some(b), Some(c)) => {
            let (sa, ca) = a.to_radians().sin_cos();
            let (sb, cb) = b.to_radians().sin_cos();
            let (sc, cc) = c.to_radians().sin_cos();
            let x1 = sb * ca;
            let y1 = -sa;
            let z1 = cb * ca;
            Vector3::new(cc * x1 - sc * y1, sc * x1 + cc * y1, z1).normalized()
        }
        (None, None, None) => None,
    }
}

/// Build the work plane oriented to `rotary`'s spindle `+Z` normal while preserving the local X
/// reference direction of `(origin, euler_deg)` projected orthogonal to the rotary normal.
pub fn rotary_work_plane(
    origin: [f64; 3],
    euler_deg: [f64; 3],
    rotary: RotaryAngles,
) -> Option<Plane> {
    let normal = rotary_spindle_normal(rotary)?;
    let euler_plane = plane_from_zxz_euler(origin, euler_deg);
    let x_proj = euler_plane.x_axis - normal * euler_plane.x_axis.dot(normal);
    let x_axis = x_proj
        .normalized()
        .or_else(|| {
            let y_axis = euler_plane.y_axis();
            let y_proj = y_axis - normal * y_axis.dot(normal);
            y_proj.normalized()
        })
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
    Some(Plane::new(
        Point3::new(origin[0], origin[1], origin[2]),
        normal,
        x_axis,
    ))
}

/// Apply the exact inverse rigid transform of an emitted `G68.2` `(origin, I, J, K)` block to
/// `body`, placing `origin` at `(0, 0, 0)` and applying `R_z(-K) * R_x(-J) * R_z(-I)`.
pub fn transform_body_to_zxz_euler(body: &Body, origin: [f64; 3], euler_deg: [f64; 3]) -> Body {
    let mut out = body.translated([-origin[0], -origin[1], -origin[2]]);
    if euler_deg[0].abs() > 1e-11 {
        out = out.rotated_about(Axis::Z, -euler_deg[0]);
    }
    if euler_deg[1].abs() > 1e-11 {
        out = out.rotated_about(Axis::X, -euler_deg[1]);
    }
    if euler_deg[2].abs() > 1e-11 {
        out = out.rotated_about(Axis::Z, -euler_deg[2]);
    }
    out
}

/// Apply the exact inverse rigid transform of `plane` to `body`, placing `plane.origin` at the
/// origin and `plane.(x_axis, y_axis, normal)` onto world `(X, Y, Z)` while preserving every ID.
pub fn transform_body_to_work_plane(body: &Body, plane: Plane) -> Body {
    let (_, euler_deg) = compute_indexed_rotary(plane, RotaryConvention::Ab);
    transform_body_to_zxz_euler(
        body,
        [plane.origin.x, plane.origin.y, plane.origin.z],
        euler_deg,
    )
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
