//! Neutral Mold & Castings data contracts: shrinkage specifications, pull-direction draft
//! and undercut analysis reports, mold-block bounds, and core/cavity split configurations.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Default straight-pull mold opening direction (`+Z`).
pub fn default_pull_direction() -> [f64; 3] {
    [0.0, 0.0, 1.0]
}

/// Default minimum draft angle threshold in degrees (`1.0 deg`).
pub fn default_min_draft_angle_deg() -> f64 {
    1.0
}

/// Isotropic or anisotropic thermal shrinkage compensation applied before core/cavity splitting.
///
/// Percentages are positive expansion compensations (e.g. `1.5` means scale factor `1.015`).
/// Any component yielding a non-positive scale factor (`percent <= -100.0`) or non-finite value
/// is refused upfront.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShrinkageSpec {
    /// Uniform thermal shrinkage compensation across X, Y, and Z (`s = 1 + percent / 100`).
    Isotropic { percent: f64 },
    /// Axis-specific thermal shrinkage compensation (`s_k = 1 + percent_k / 100`).
    Anisotropic {
        x_percent: f64,
        y_percent: f64,
        z_percent: f64,
    },
}

impl ShrinkageSpec {
    /// Construct an isotropic shrinkage compensation in percent.
    pub fn isotropic(percent: f64) -> Self {
        Self::Isotropic { percent }
    }

    /// Construct an anisotropic shrinkage compensation in percent along `(x, y, z)`.
    pub fn anisotropic(x_percent: f64, y_percent: f64, z_percent: f64) -> Self {
        Self::Anisotropic {
            x_percent,
            y_percent,
            z_percent,
        }
    }

    /// Compute and validate the positive finite scale factors `[sx, sy, sz]`.
    pub fn scale_factors(&self) -> Result<[f64; 3], String> {
        let raw = match *self {
            Self::Isotropic { percent } => [percent, percent, percent],
            Self::Anisotropic {
                x_percent,
                y_percent,
                z_percent,
            } => [x_percent, y_percent, z_percent],
        };
        let names = ["x", "y", "z"];
        let mut factors = [1.0; 3];
        for i in 0..3 {
            let p = raw[i];
            if !p.is_finite() {
                return Err(format!(
                    "shrinkage `{}_percent` must be finite, got {p}",
                    names[i]
                ));
            }
            let s = 1.0 + p / 100.0;
            if !s.is_finite() || s <= 0.0 {
                return Err(format!(
                    "shrinkage `{}_percent` ({p}%) yields non-positive scale factor {s}",
                    names[i]
                ));
            }
            factors[i] = s;
        }
        Ok(factors)
    }

    /// Validate that every axis produces a strictly positive finite scale factor.
    pub fn validate(&self) -> Result<(), String> {
        self.scale_factors().map(|_| ())
    }

    /// Whether all three scale factors are identical within floating-point tolerance.
    pub fn is_isotropic(&self) -> bool {
        match *self {
            Self::Isotropic { .. } => true,
            Self::Anisotropic {
                x_percent,
                y_percent,
                z_percent,
            } => (x_percent - y_percent).abs() <= 1e-12 && (y_percent - z_percent).abs() <= 1e-12,
        }
    }

    /// Expected closed-form volume ratio `sx * sy * sz`.
    pub fn expected_volume_ratio(&self) -> Result<f64, String> {
        let [sx, sy, sz] = self.scale_factors()?;
        Ok(sx * sy * sz)
    }
}

/// Which mold half a face belongs to relative to the pull direction.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum MoldSide {
    /// Outward normal leans toward `+pull_direction`.
    Cavity,
    /// Outward normal leans toward `-pull_direction`.
    Core,
    /// Face crosses the silhouette (`n . pull == 0`) or runs parallel to the pull direction.
    Straddling,
}

/// Manufacturing draft/undercut classification of a single face along the mold pull axis.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum DraftClassification {
    /// Every sample satisfies `|draft_deg| >= min_draft_angle_deg` with clear straight-pull path.
    PositiveDraft,
    /// Clear straight-pull path, but at least one sample has `0 < |draft_deg| < min_draft_angle_deg`.
    InsufficientDraft,
    /// Face is vertical (`|draft_deg| == 0`) along the pull direction without overhanging occlusion.
    ZeroDraft,
    /// Face is geometrically occluded along its pull half-ray (overhang / internal lip / reverse trap).
    Undercut,
}

/// Per-face draft-angle and undercut analysis entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FaceDraftEntry {
    /// Persistent topology face identifier (`EntityId::value()`).
    pub face_id: u64,
    /// Minimum signed draft angle `asin(n . pull)` in degrees across face samples (`[-90, 90]`).
    pub min_draft_deg: f64,
    /// Maximum signed draft angle `asin(n . pull)` in degrees across face samples (`[-90, 90]`).
    pub max_draft_deg: f64,
    /// Cavity / Core / Straddling side relative to `pull_direction`.
    pub side: MoldSide,
    /// Draft manufacturability classification.
    pub classification: DraftClassification,
    /// True when an outward pull-direction ray from the face re-enters the solid body.
    pub ray_undercut: bool,
}

/// Deterministic pull-direction draft-angle and undercut analysis report keyed by `FaceId`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftAnalysisReport {
    /// Unit pull direction `[x, y, z]`.
    pub pull_direction: [f64; 3],
    /// Minimum required draft angle threshold in degrees.
    pub min_draft_angle_deg: f64,
    /// Per-face analysis results in deterministic ascending `FaceId` order.
    pub faces: BTreeMap<u64, FaceDraftEntry>,
    /// Sorted list of face IDs classified as [`DraftClassification::Undercut`].
    pub undercut_face_ids: Vec<u64>,
    /// Number of faces classified as [`DraftClassification::PositiveDraft`].
    pub positive_draft_count: usize,
    /// Number of faces classified as [`DraftClassification::InsufficientDraft`].
    pub insufficient_draft_count: usize,
    /// Number of faces classified as [`DraftClassification::ZeroDraft`].
    pub zero_draft_count: usize,
    /// Number of faces classified as [`DraftClassification::Undercut`].
    pub undercut_count: usize,
}

/// Enclosing mold-block specification: either positive clearance padding around the part AABB
/// or explicit world-space min/max bounds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MoldBlockSpec {
    /// Positive clearance margins around the shrinkage-compensated part bounding box in pull frame.
    Padding {
        pad_xy_mm: f64,
        pad_z_plus_mm: f64,
        pad_z_minus_mm: f64,
    },
    /// Explicit axis-aligned bounding box `[min_x, min_y, min_z]` to `[max_x, max_y, max_z]`.
    Bounds { min: [f64; 3], max: [f64; 3] },
}

impl MoldBlockSpec {
    /// Construct clearance padding around the part AABB.
    pub fn padding(pad_xy_mm: f64, pad_z_plus_mm: f64, pad_z_minus_mm: f64) -> Self {
        Self::Padding {
            pad_xy_mm,
            pad_z_plus_mm,
            pad_z_minus_mm,
        }
    }

    /// Construct explicit enclosing mold-block bounds.
    pub fn bounds(min: [f64; 3], max: [f64; 3]) -> Self {
        Self::Bounds { min, max }
    }

    /// Validate that padding or explicit bounds are strictly positive and finite.
    pub fn validate(&self) -> Result<(), String> {
        match *self {
            Self::Padding {
                pad_xy_mm,
                pad_z_plus_mm,
                pad_z_minus_mm,
            } => {
                for (name, val) in [
                    ("pad_xy_mm", pad_xy_mm),
                    ("pad_z_plus_mm", pad_z_plus_mm),
                    ("pad_z_minus_mm", pad_z_minus_mm),
                ] {
                    if !val.is_finite() || val <= 0.0 {
                        return Err(format!(
                            "mold block `{name}` must be finite and > 0, got {val}"
                        ));
                    }
                }
                Ok(())
            }
            Self::Bounds { min, max } => {
                let axes = ["x", "y", "z"];
                for i in 0..3 {
                    if !min[i].is_finite() || !max[i].is_finite() {
                        return Err(format!("mold block bounds on `{}` must be finite", axes[i]));
                    }
                    if max[i] <= min[i] {
                        return Err(format!(
                            "mold block `max[{}]` ({}) must be strictly greater than `min[{}]` ({})",
                            axes[i], max[i], axes[i], min[i]
                        ));
                    }
                }
                Ok(())
            }
        }
    }
}

/// Complete specification for core/cavity mold-block splitting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoldSplitSpec {
    /// Straight-pull mold opening direction (default `[0, 0, 1]`).
    #[serde(default = "default_pull_direction")]
    pub pull_direction: [f64; 3],
    /// Minimum draft angle threshold in degrees, strictly in `(0, 89)` (default `1.0`).
    #[serde(default = "default_min_draft_angle_deg")]
    pub min_draft_angle_deg: f64,
    /// Optional thermal shrinkage compensation applied prior to block split.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shrinkage: Option<ShrinkageSpec>,
    /// Optional scaling origin for shrinkage compensation (defaults to part centroid).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shrinkage_origin: Option<[f64; 3]>,
    /// Enclosing mold-block dimensions (clearance padding or explicit bounds).
    pub block: MoldBlockSpec,
    /// Optional explicit parting plane offset along `pull_direction` (inferred from parting loop when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parting_plane_z: Option<f64>,
}

impl MoldSplitSpec {
    /// Validate pull direction, draft threshold, shrinkage spec, and mold-block spec.
    pub fn validate(&self) -> Result<(), String> {
        validate_pull_direction(self.pull_direction)?;
        validate_min_draft_angle(self.min_draft_angle_deg)?;
        if let Some(s) = &self.shrinkage {
            s.validate()?;
        }
        if let Some(origin) = self.shrinkage_origin
            && origin.iter().any(|v| !v.is_finite())
        {
            return Err("mold `shrinkage_origin` coordinates must be finite".to_owned());
        }
        self.block.validate()?;
        if let Some(z) = self.parting_plane_z
            && !z.is_finite()
        {
            return Err(format!("mold `parting_plane_z` must be finite, got {z}"));
        }
        Ok(())
    }
}

/// Validate a mold pull direction vector (`finite` and `length > 1e-12`).
pub fn validate_pull_direction(dir: [f64; 3]) -> Result<[f64; 3], String> {
    if dir.iter().any(|v| !v.is_finite()) {
        return Err("mold `pull_direction` components must be finite".to_owned());
    }
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if !len.is_finite() || len <= 1e-12 {
        return Err("mold `pull_direction` must be non-zero".to_owned());
    }
    Ok([dir[0] / len, dir[1] / len, dir[2] / len])
}

/// Validate a minimum draft angle threshold in degrees (`(0.0, 89.0)`).
pub fn validate_min_draft_angle(deg: f64) -> Result<(), String> {
    if !deg.is_finite() || deg <= 0.0 || deg >= 89.0 {
        return Err(format!(
            "mold `min_draft_angle_deg` is {deg}; must be finite and strictly in (0, 89)"
        ));
    }
    Ok(())
}
