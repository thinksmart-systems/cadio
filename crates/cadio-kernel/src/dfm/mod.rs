//! Deterministic Design for Manufacturability (DFM) evaluators for 3D printing and CNC milling.
//!
//! Every evaluator reads the exact B-Rep solid boundary directly, respects `Face::sense`, and uses
//! ordered collections (`BTreeMap`/`BTreeSet`) so results are completely deterministic.

pub mod cnc;
pub mod overhang;

pub use cnc::{
    CncConfig, CncReport, InternalFilletViolation, PocketAspectViolation, UndercutReason,
    UndercutViolation, evaluate_cnc_machinability, max_pocket_aspect_ratio, min_internal_fillet,
    no_undercuts,
};
pub use overhang::{OverhangReport, evaluate_overhang};

use std::collections::BTreeMap;

use cadio_model::{EntityId, Face, Point3, Sense, SurfaceDef, Tolerance, Vector3};

use crate::error::KernelError;
use crate::surface_eval::SurfaceEval;

/// Evaluate the outward unit normal of `face` on `surface` at parameter `(u, v)`.
pub(crate) fn outward_normal_uv(
    surface: &SurfaceDef,
    face: &Face,
    u: f64,
    v: f64,
) -> Option<Vector3> {
    let raw = surface.eval(u, v).normal.normalized()?;
    Some(match face.sense {
        Sense::Forward => raw,
        Sense::Reversed => raw * -1.0,
    })
}

/// Evaluate the outward unit normal of `face` on `surface` at a 3D point on the face.
pub(crate) fn outward_normal_at_point(
    surface: &SurfaceDef,
    face: &Face,
    point: Point3,
    linear_tol: f64,
) -> Option<Vector3> {
    if let SurfaceDef::Plane { normal, .. } = surface {
        let n = normal.normalized()?;
        return Some(match face.sense {
            Sense::Forward => n,
            Sense::Reversed => n * -1.0,
        });
    }
    let proj = surface.closest_point(point, None, linear_tol)?;
    outward_normal_uv(surface, face, proj.u, proj.v)
}

/// Build an ordered map from each edge id to the `(face_index, coedge_sense)` entries using it.
pub(crate) fn edge_users(faces: &[&Face]) -> BTreeMap<EntityId, Vec<(usize, Sense)>> {
    let mut users: BTreeMap<EntityId, Vec<(usize, Sense)>> = BTreeMap::new();
    for (face_idx, face) in faces.iter().enumerate() {
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                users
                    .entry(coedge.edge)
                    .or_default()
                    .push((face_idx, coedge.sense));
            }
        }
    }
    users
}

/// Validate that `tolerance` has positive finite linear and angular bounds.
pub(crate) fn validate_tolerance(tolerance: Tolerance) -> Result<(), KernelError> {
    if !(tolerance.linear().is_finite() && tolerance.linear() > 0.0) {
        return Err(KernelError::Degenerate {
            what: "the DFM tolerance must be a positive finite distance",
        });
    }
    if !(tolerance.angular().is_finite() && tolerance.angular() > 0.0) {
        return Err(KernelError::Degenerate {
            what: "the DFM tolerance must be a positive finite angle",
        });
    }
    Ok(())
}

/// Normalize a direction vector, returning a degenerate error if zero or non-finite.
pub(crate) fn normalize_axis(axis: Vector3, what: &'static str) -> Result<Vector3, KernelError> {
    if !(axis.x.is_finite() && axis.y.is_finite() && axis.z.is_finite()) {
        return Err(KernelError::Degenerate { what });
    }
    axis.normalized().ok_or(KernelError::Degenerate { what })
}
