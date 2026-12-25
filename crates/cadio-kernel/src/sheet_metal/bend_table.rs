//! Closed-form sheet metal bend formulas (`OSSB`, `BA`, `BD`) and deterministic bend-table
//! extraction.

use std::f64::consts::PI;

use cadio_model::sheet_metal::{BendSpec, BendTableRow, SheetMetalModel};

use crate::capability::Capability;
use crate::error::KernelError;

use super::unfold::unfold_flat_pattern;

/// Closed-form geometric bend metrics for one cylindrical sheet metal bend.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BendMetrics {
    /// Bend angle in degrees `(0, 180)`.
    pub angle_deg: f64,
    /// Bend angle in radians `(0, pi)`.
    pub angle_rad: f64,
    /// Inside cylindrical bend radius `R_i >= 0` in millimetres.
    pub inside_radius_mm: f64,
    /// Outside cylindrical bend radius `R_o = R_i + t` in millimetres.
    pub outside_radius_mm: f64,
    /// Constant sheet thickness `t > 0` in millimetres.
    pub thickness_mm: f64,
    /// Neutral-axis K-factor `K in (0, 1]`.
    pub k_factor: f64,
    /// Outside setback `OSSB = (R_i + t) * tan(theta / 2)` in millimetres.
    pub outside_setback_mm: f64,
    /// Neutral-axis bend allowance `BA = (pi / 180) * theta * (R_i + K * t)` in millimetres.
    pub bend_allowance_mm: f64,
    /// Bend deduction `BD = 2 * OSSB - BA` in millimetres.
    pub bend_deduction_mm: f64,
}

/// Compute outside setback `OSSB = (R_i + t) * tan(theta / 2)`.
pub fn outside_setback(angle_deg: f64, inside_radius_mm: f64, thickness_mm: f64) -> f64 {
    let half_rad = 0.5 * angle_deg.to_radians();
    (inside_radius_mm + thickness_mm) * half_rad.tan()
}

/// Compute neutral-axis bend allowance `BA = (pi / 180) * theta * (R_i + K * t)`.
pub fn bend_allowance(
    angle_deg: f64,
    inside_radius_mm: f64,
    thickness_mm: f64,
    k_factor: f64,
) -> f64 {
    (PI / 180.0) * angle_deg * (inside_radius_mm + k_factor * thickness_mm)
}

/// Compute bend deduction `BD = 2 * OSSB - BA`.
pub fn bend_deduction(
    angle_deg: f64,
    inside_radius_mm: f64,
    thickness_mm: f64,
    k_factor: f64,
) -> f64 {
    let ossb = outside_setback(angle_deg, inside_radius_mm, thickness_mm);
    let ba = bend_allowance(angle_deg, inside_radius_mm, thickness_mm, k_factor);
    2.0 * ossb - ba
}

/// Validate bend parameters and compute exact closed-form [`BendMetrics`].
pub fn compute_bend_metrics(
    angle_deg: f64,
    inside_radius_mm: f64,
    thickness_mm: f64,
    k_factor: f64,
) -> Result<BendMetrics, KernelError> {
    if !thickness_mm.is_finite() || thickness_mm <= 0.0 {
        return Err(KernelError::Degenerate {
            what: "sheet metal thickness_mm must be finite and > 0",
        });
    }
    if !k_factor.is_finite() || k_factor <= 0.0 || k_factor > 1.0 {
        return Err(KernelError::unsupported(
            Capability::Thickness,
            format!("sheet metal k_factor ({k_factor}) must be finite and in (0.0, 1.0]"),
        ));
    }
    if !inside_radius_mm.is_finite() || inside_radius_mm < 0.0 {
        return Err(KernelError::Degenerate {
            what: "sheet metal inside_radius_mm must be finite and >= 0",
        });
    }
    if !angle_deg.is_finite() || angle_deg <= 0.0 || angle_deg >= 180.0 {
        return Err(KernelError::unsupported(
            Capability::Thickness,
            format!("sheet metal bend angle ({angle_deg} deg) must be strictly in (0, 180)"),
        ));
    }
    let angle_rad = angle_deg * (PI / 180.0);
    let outside_radius_mm = inside_radius_mm + thickness_mm;
    let outside_setback_mm = outside_radius_mm * (0.5 * angle_rad).tan();
    let bend_allowance_mm = angle_rad * (inside_radius_mm + k_factor * thickness_mm);
    let bend_deduction_mm = 2.0 * outside_setback_mm - bend_allowance_mm;
    if !outside_setback_mm.is_finite()
        || !bend_allowance_mm.is_finite()
        || !bend_deduction_mm.is_finite()
    {
        return Err(KernelError::Degenerate {
            what: "sheet metal bend metrics overflowed finite range",
        });
    }
    Ok(BendMetrics {
        angle_deg,
        angle_rad,
        inside_radius_mm,
        outside_radius_mm,
        thickness_mm,
        k_factor,
        outside_setback_mm,
        bend_allowance_mm,
        bend_deduction_mm,
    })
}

/// Compute exact [`BendMetrics`] for one [`BendSpec`] at sheet thickness `thickness_mm`.
pub fn bend_metrics_for(spec: &BendSpec, thickness_mm: f64) -> Result<BendMetrics, KernelError> {
    compute_bend_metrics(
        spec.angle_deg,
        spec.inside_radius_mm,
        thickness_mm,
        spec.k_factor,
    )
}

/// Extract the deterministic bend table (sorted by `bend_id`) for `model`, including exact
/// unfolded 2D centerline endpoints and DXF layers (`BEND_UP` / `BEND_DOWN`).
pub fn extract_bend_table(model: &SheetMetalModel) -> Result<Vec<BendTableRow>, KernelError> {
    let flat = unfold_flat_pattern(model)?;
    Ok(flat.bend_table)
}
