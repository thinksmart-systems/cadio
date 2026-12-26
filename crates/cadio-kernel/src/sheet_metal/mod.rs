//! Constant-thickness sheet metal B-Rep modeling, closed-form K-factor bend allowance,
//! corner bend relief cutouts, deterministic bend tables, and exact 2D flat-pattern unfolding.
//!
//! Supported closure (Wave 2A Track 2A-2):
//! - Planar constant-thickness base flanges (`thickness_mm > 0`, `k_factor in (0, 1]`,
//!   `inside_radius_mm >= 0`) with optional interior cutouts.
//! - Ordered trees of cylindrical edge bend flanges (`BendDirection::{Up, Down}`,
//!   `angle_deg in (0, 180)`) satisfying exact `OSSB = (R_i + t) * tan(theta / 2)`,
//!   `BA = (pi / 180) * theta * (R_i + K * t)`, and `BD = 2 * OSSB - BA`.
//! - Corner bend relief cutouts (`Rectangular`, `Obround`, `Tear`).
//! - Exact 2D flat-pattern unfolding with per-flange overlap and contour self-intersection checks.
//! - Explicit [`crate::KernelError`] refusals for non-developable surfaces, variable-thickness
//!   solids, out-of-range parameters, and self-intersecting bends.

pub mod bend_table;
pub mod flange;
pub mod relief;
pub mod unfold;

pub use bend_table::{
    BendMetrics, bend_allowance, bend_deduction, bend_metrics_for, compute_bend_metrics,
    extract_bend_table, outside_setback,
};
pub use flange::{build_sheet_metal_body, validate_sheet_metal_body};
pub use unfold::{BendLine, FlatPattern, FlatSegment, ReliefContour, unfold_flat_pattern};

use cadio_model::sheet_metal::SheetMetalModel;
use cadio_model::{Body, Tolerance};

use crate::error::KernelError;

/// Combined evaluation of a [`SheetMetalModel`]: its validated 3D folded B-Rep [`Body`] and its
/// exact unfolded 2D [`FlatPattern`].
#[derive(Clone, Debug)]
pub struct SheetMetalEvaluation {
    pub body: Body,
    pub flat_pattern: FlatPattern,
}

/// Build the folded 3D B-Rep solid and unfold the exact 2D flat pattern for `model`.
pub fn evaluate_sheet_metal(
    model: &SheetMetalModel,
    tolerance: Tolerance,
) -> Result<SheetMetalEvaluation, KernelError> {
    let body = build_sheet_metal_body(model, tolerance)?;
    let flat_pattern = unfold_flat_pattern(model)?;
    Ok(SheetMetalEvaluation { body, flat_pattern })
}
