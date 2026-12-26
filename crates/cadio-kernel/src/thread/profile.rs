//! ISO 68-1 metric triangular thread basic profile mathematics.
//!
//! All dimensions follow ISO 68-1:
//! - Flank angle `60°` (half-angle `30°`)
//! - Fundamental triangle height `H = (sqrt(3) / 2) * P`
//! - External crest flat `P / 8` at major diameter `d`
//! - External root flat `P / 4` at minor diameter `d1 = d - 2 * (5 / 8) * H`
//! - Pitch diameter `d2 = d - 2 * (3 / 8) * H = d - (3 / 4) * H`
//! - Basic thread height `h = (5 / 8) * H`

use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::error::KernelError;

/// Screw thread handedness.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Handedness {
    /// Standard right-hand thread (advances along `+Z` when turned clockwise from `-Z`).
    #[default]
    Right,
    /// Left-hand thread (opposite helical sense).
    Left,
}

impl Handedness {
    /// Directional sign of azimuthal advance along `+Z` (`+1.0` for right-hand, `-1.0` for left-hand).
    pub fn sign(self) -> f64 {
        match self {
            Handedness::Right => 1.0,
            Handedness::Left => -1.0,
        }
    }

    /// Canonical lowercase label for serialization and metadata.
    pub fn label(self) -> &'static str {
        match self {
            Handedness::Right => "right",
            Handedness::Left => "left",
        }
    }
}

/// Representation mode for generated thread solids.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ThreadMode {
    /// Lightweight schematic cylinder at nominal major diameter carrying structured thread metadata.
    Cosmetic,
    /// Exact swept/skinned helical B-Rep solid with ISO 68-1 triangular flanks and runout ramps.
    #[default]
    TrueHelical,
}

impl ThreadMode {
    /// Canonical lowercase label for serialization and metadata.
    pub fn label(self) -> &'static str {
        match self {
            ThreadMode::Cosmetic => "cosmetic",
            ThreadMode::TrueHelical => "true_helical",
        }
    }
}

/// Smooth azimuthal phase intervals partitioning `[0, 1]` at the exact ISO 68-1 crease boundaries.
///
/// The four profile creases sit at `u = 0.0`, `0.125` (crest end), `0.4375` (root start), and
/// `0.6875` (root end), giving four `C^infinity` helical strips per turn.
pub(crate) const STRIP_INTERVALS: [(f64, f64); 4] = [
    (0.0, 0.125),     // crest flat: P / 8 (45.0 deg)
    (0.125, 0.4375),  // descending 60° flank (112.5 deg)
    (0.4375, 0.6875), // root flat: P / 4 (90.0 deg)
    (0.6875, 1.0),    // ascending 60° flank (112.5 deg)
];

/// Derived ISO 68-1 metric external thread basic profile dimensions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Iso68Profile {
    /// Nominal / major diameter `d` (mm).
    pub nominal_diameter_mm: f64,
    /// Axial thread pitch `P` (mm).
    pub pitch_mm: f64,
    /// Fundamental triangle height `H = (sqrt(3) / 2) * P` (mm).
    pub fundamental_height_mm: f64,
    /// Truncated basic thread radial height `h = (5 / 8) * H` (mm).
    pub thread_depth_mm: f64,
    /// Pitch diameter `d2 = d - (3 / 4) * H` (mm).
    pub pitch_diameter_mm: f64,
    /// External minor diameter `d1 = d - 2 * (5 / 8) * H` (mm).
    pub minor_diameter_mm: f64,
    /// Crest truncation flat width `P / 8` (mm).
    pub crest_flat_mm: f64,
    /// Root truncation flat width `P / 4` (mm).
    pub root_flat_mm: f64,
    /// Included flank angle in degrees (`60.0°`).
    pub flank_angle_deg: f64,
}

impl Iso68Profile {
    /// Compute and validate the ISO 68-1 metric thread basic profile for `(nominal_diameter_mm, pitch_mm)`.
    pub fn from_metric(nominal_diameter_mm: f64, pitch_mm: f64) -> Result<Self, KernelError> {
        if !nominal_diameter_mm.is_finite() || nominal_diameter_mm <= 0.0 {
            return Err(KernelError::Degenerate {
                what: "thread nominal_diameter_mm must be finite and positive",
            });
        }
        if !pitch_mm.is_finite() || pitch_mm <= 0.0 {
            return Err(KernelError::Degenerate {
                what: "thread pitch_mm must be finite and positive",
            });
        }
        if pitch_mm >= nominal_diameter_mm {
            return Err(KernelError::Degenerate {
                what: "thread pitch_mm must be strictly smaller than nominal_diameter_mm",
            });
        }
        let fundamental_height_mm = 0.5 * 3.0_f64.sqrt() * pitch_mm;
        let thread_depth_mm = (5.0 / 8.0) * fundamental_height_mm;
        let pitch_diameter_mm = nominal_diameter_mm - 0.75 * fundamental_height_mm;
        let minor_diameter_mm = nominal_diameter_mm - 2.0 * thread_depth_mm;
        if !minor_diameter_mm.is_finite() || minor_diameter_mm <= nominal_diameter_mm * 1e-4 {
            return Err(KernelError::Degenerate {
                what: "thread depth collapses core minor diameter to non-positive radius",
            });
        }
        Ok(Self {
            nominal_diameter_mm,
            pitch_mm,
            fundamental_height_mm,
            thread_depth_mm,
            pitch_diameter_mm,
            minor_diameter_mm,
            crest_flat_mm: pitch_mm * 0.125,
            root_flat_mm: pitch_mm * 0.25,
            flank_angle_deg: 60.0,
        })
    }

    /// Major (crest) radius `d / 2` in millimetres.
    pub fn major_radius_mm(&self) -> f64 {
        self.nominal_diameter_mm * 0.5
    }

    /// Pitch radius `d2 / 2` in millimetres.
    pub fn pitch_radius_mm(&self) -> f64 {
        self.pitch_diameter_mm * 0.5
    }

    /// Minor (root) radius `d1 / 2` in millimetres.
    pub fn minor_radius_mm(&self) -> f64 {
        self.minor_diameter_mm * 0.5
    }

    /// Normalized radial height factor `f(u) in [0.0, 1.0]` for periodic phase `u in [0, 1)`.
    ///
    /// - `[0.0, 0.125]`: crest flat (`1.0`, width `P/8`)
    /// - `[0.125, 0.4375]`: descending 60° flank (`1.0 -> 0.0`, width `5P/16`)
    /// - `[0.4375, 0.6875]`: root flat (`0.0`, width `P/4`)
    /// - `[0.6875, 1.0]`: ascending 60° flank (`0.0 -> 1.0`, width `5P/16`)
    pub fn height_factor(phase: f64) -> f64 {
        let u = phase.rem_euclid(1.0);
        if u <= 0.125 {
            1.0
        } else if u <= 0.4375 {
            1.0 - (u - 0.125) / 0.3125
        } else if u <= 0.6875 {
            0.0
        } else {
            (u - 0.6875) / 0.3125
        }
    }

    /// Thread radius at periodic phase `phase in [0, 1)` and runout envelope `runout_scale in [0, 1]`.
    pub fn radius_at(&self, phase: f64, runout_scale: f64) -> f64 {
        let s = runout_scale.clamp(0.0, 1.0);
        self.minor_radius_mm() + s * self.thread_depth_mm * Self::height_factor(phase)
    }

    /// Exact closed-form cross-sectional area perpendicular to the thread axis at envelope `scale`.
    ///
    /// Derived from `A = pi * integral_0^1 (r1 + scale * h * f(u))^2 du`:
    /// `A = pi * (r1^2 + (7/8) * r1 * (scale * h) + (1/3) * (scale * h)^2)`.
    pub fn cross_section_area_mm2(&self, runout_scale: f64) -> f64 {
        let r1 = self.minor_radius_mm();
        let h = self.thread_depth_mm * runout_scale.clamp(0.0, 1.0);
        PI * (r1 * r1 + 0.875 * r1 * h + (h * h) / 3.0)
    }
}

/// Structured thread callout metadata preserved for both cosmetic and true-helical threads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThreadMetadata {
    /// ISO metric designation string (e.g. `"M8x1.25"` or `"M10x1.5"`).
    pub designation: String,
    /// Nominal major diameter `d` (mm).
    pub nominal_diameter_mm: f64,
    /// Thread pitch `P` (mm).
    pub pitch_mm: f64,
    /// Pitch diameter `d2` (mm).
    pub pitch_diameter_mm: f64,
    /// Minor diameter `d1` (mm).
    pub minor_diameter_mm: f64,
    /// Axial threaded length `L` (mm).
    pub length_mm: f64,
    /// Thread handedness.
    pub handedness: Handedness,
    /// Geometry representation mode.
    pub mode: ThreadMode,
    /// Standard tolerance class label (e.g. `"6g"` for external metric threads).
    pub tolerance_class: String,
}

/// Format an ISO metric thread designation such as `"M8x1.25"` or `"M10x1.5"`.
pub fn format_iso_designation(nominal_diameter_mm: f64, pitch_mm: f64) -> String {
    format!(
        "M{}x{}",
        trim_decimal(nominal_diameter_mm),
        trim_decimal(pitch_mm)
    )
}

fn trim_decimal(value: f64) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    if (rounded - rounded.round()).abs() <= 1e-6 {
        format!("{}", rounded.round() as i64)
    } else {
        let s = format!("{rounded:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}
