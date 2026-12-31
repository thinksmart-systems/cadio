//! Analytic helical curve (`Helix`) and exact watertight B-Rep coil spring generator.
//!
//! Constructs closed, manifold, deterministic B-Rep helical coil spring solids along world `+Z`
//! over `z in [0, working_length_mm]` with exact rational quadratic circular cross-sections,
//! cubic helical interpolation, and planar end caps (`Open` or `ClosedAndGround`).
//!
//! Invalid dimensions (non-positive parameters, `mean_diameter_mm <= wire_diameter_mm`,
//! `compressed_length_mm > free_length_mm`) and **coil bind** (`working_length_mm <= solid_height`
//! within the engineering clearance guard) are refused explicitly via [`SpringError`] without
//! constructing partial geometry.

mod brep;
mod helix;

use std::f64::consts::PI;
use std::fmt;

use cadio_model::{Body, Tolerance};
use serde::{Deserialize, Serialize};

pub use helix::{Helix, HelixFrame};

use crate::error::KernelError;

/// End-conditioning style of a helical compression coil spring.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpringEndStyle {
    /// Plain open helical ends capped on exact planes orthogonal to the helix end tangents.
    Open,
    /// One closed dead coil at each end, ground flat onto horizontal planes `z = 0` and
    /// `z = working_length_mm` (total coils `N_t = active_coils + 2.0`).
    #[default]
    ClosedAndGround,
}

impl SpringEndStyle {
    /// Canonical lowercase label matching command schemas (`"open"` or `"closed_and_ground"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::ClosedAndGround => "closed_and_ground",
        }
    }

    /// Parse from a command or DSL string label.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "open" | "plain" => Some(Self::Open),
            "closed_and_ground" | "closed-and-ground" | "closedandground" | "ground" => {
                Some(Self::ClosedAndGround)
            }
            _ => None,
        }
    }
}

/// Parametric engineering specification for an analytic helical coil spring along `+Z`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoilSpringSpec {
    /// Wire cross-section diameter `d` in millimetres (`> 0.0`).
    pub wire_diameter_mm: f64,
    /// Mean helix coil diameter `D` in millimetres (`D > d`).
    pub mean_diameter_mm: f64,
    /// Number of active working coils `N_a` (`>= 0.5`).
    pub active_coils: f64,
    /// Unloaded free length `L_free` in millimetres.
    pub free_length_mm: f64,
    /// Optional explicit compressed/installed length `L_comp` in millimetres (`<= free_length_mm`).
    pub compressed_length_mm: Option<f64>,
    /// Axial compression travel in millimetres (`>= 0.0`), subtracted from
    /// `compressed_length_mm.unwrap_or(free_length_mm)`.
    pub travel_mm: f64,
    /// Right-handed (`true`, default) or left-handed (`false`) helical winding.
    pub right_handed: bool,
    /// End geometry style (`Open` or `ClosedAndGround`).
    pub end_style: SpringEndStyle,
}

impl CoilSpringSpec {
    /// Construct a right-handed `ClosedAndGround` compression spring specification at free length.
    pub fn new(
        wire_diameter_mm: f64,
        mean_diameter_mm: f64,
        active_coils: f64,
        free_length_mm: f64,
    ) -> Self {
        Self {
            wire_diameter_mm,
            mean_diameter_mm,
            active_coils,
            free_length_mm,
            compressed_length_mm: None,
            travel_mm: 0.0,
            right_handed: true,
            end_style: SpringEndStyle::ClosedAndGround,
        }
    }

    /// Set an explicit compressed/installed length in millimetres.
    pub fn with_compressed_length(mut self, compressed_length_mm: f64) -> Self {
        self.compressed_length_mm = Some(compressed_length_mm);
        self
    }

    /// Set axial compression travel in millimetres.
    pub fn with_travel(mut self, travel_mm: f64) -> Self {
        self.travel_mm = travel_mm;
        self
    }

    /// Set helix winding handedness (`true` = right-handed, `false` = left-handed).
    pub fn with_right_handed(mut self, right_handed: bool) -> Self {
        self.right_handed = right_handed;
        self
    }

    /// Set end conditioning style (`Open` or `ClosedAndGround`).
    pub fn with_end_style(mut self, end_style: SpringEndStyle) -> Self {
        self.end_style = end_style;
        self
    }

    /// Effective working axial length `L_work = compressed_length.unwrap_or(free_length) - travel`.
    pub fn working_length_mm(&self) -> f64 {
        self.compressed_length_mm.unwrap_or(self.free_length_mm) - self.travel_mm
    }

    /// Total number of turns `N_t` (`N_a` for `Open`, `N_a + 2.0` for `ClosedAndGround`).
    pub fn total_coils(&self) -> f64 {
        match self.end_style {
            SpringEndStyle::Open => self.active_coils,
            SpringEndStyle::ClosedAndGround => self.active_coils + 2.0,
        }
    }

    /// Theoretical solid height `H_s` where adjacent wire coils make hard contact.
    ///
    /// Follows Shigley Table 10-1:
    /// - `Open`: `(active_coils + 1.0) * wire_diameter_mm`
    /// - `ClosedAndGround`: `(active_coils + 2.0) * wire_diameter_mm`
    pub fn solid_height_mm(&self) -> f64 {
        match self.end_style {
            SpringEndStyle::Open => (self.active_coils + 1.0) * self.wire_diameter_mm,
            SpringEndStyle::ClosedAndGround => (self.active_coils + 2.0) * self.wire_diameter_mm,
        }
    }

    /// Minimum permissible working length incorporating the positive inter-coil clearance guard
    /// and helical lead-angle projection so adjacent wire coils never self-intersect.
    pub fn min_working_length_mm(&self) -> f64 {
        let d = self.wire_diameter_mm;
        let mean_circ = PI * self.mean_diameter_mm;
        // Perpendicular inter-coil clearance requires P * cos(alpha) > d * (1 + guard).
        let guarded_d = d * (1.0 + COIL_BIND_CLEARANCE_FRACTION);
        let ratio = (guarded_d / mean_circ).min(0.95);
        let min_pitch = guarded_d / (1.0 - ratio * ratio).sqrt();
        let min_from_pitch = match self.end_style {
            SpringEndStyle::Open => self.active_coils * min_pitch + d,
            SpringEndStyle::ClosedAndGround => (self.active_coils + 2.0) * min_pitch,
        };
        let min_from_solid = self.solid_height_mm() + (COIL_BIND_MIN_CLEARANCE_MM).max(0.01 * d);
        min_from_pitch.max(min_from_solid)
    }

    /// Spring index `C = D / d`.
    pub fn spring_index(&self) -> f64 {
        self.mean_diameter_mm / self.wire_diameter_mm
    }

    /// Outer envelope diameter `D_out = D + d`.
    pub fn outer_diameter_mm(&self) -> f64 {
        self.mean_diameter_mm + self.wire_diameter_mm
    }

    /// Inner clear bore diameter `D_in = D - d`.
    pub fn inner_diameter_mm(&self) -> f64 {
        self.mean_diameter_mm - self.wire_diameter_mm
    }

    /// Validate all engineering constraints (finite positive dimensions, `D > d`, valid lengths,
    /// and strict non-coil-bind clearance) and compute derived analytical properties.
    pub fn validate(&self) -> Result<CoilSpringProperties, SpringError> {
        let require_pos = |name: &'static str, v: f64| -> Result<f64, SpringError> {
            if !v.is_finite() || v <= 0.0 {
                return Err(SpringError::InvalidDimension {
                    parameter: name,
                    value: v,
                    reason: "must be finite and strictly positive",
                });
            }
            Ok(v)
        };

        let d = require_pos("wire_diameter_mm", self.wire_diameter_mm)?;
        let mean_d = require_pos("mean_diameter_mm", self.mean_diameter_mm)?;
        let active_coils = require_pos("active_coils", self.active_coils)?;
        let free_len = require_pos("free_length_mm", self.free_length_mm)?;

        if active_coils < 0.5 {
            return Err(SpringError::InvalidDimension {
                parameter: "active_coils",
                value: active_coils,
                reason: "must be at least 0.5 active turns",
            });
        }
        if !self.travel_mm.is_finite() || self.travel_mm < 0.0 {
            return Err(SpringError::InvalidDimension {
                parameter: "travel_mm",
                value: self.travel_mm,
                reason: "must be finite and non-negative",
            });
        }
        if let Some(comp) = self.compressed_length_mm {
            let comp = require_pos("compressed_length_mm", comp)?;
            if comp > free_len + 1e-9 {
                return Err(SpringError::InvalidDimension {
                    parameter: "compressed_length_mm",
                    value: comp,
                    reason: "compressed length cannot exceed free_length_mm",
                });
            }
        }
        if mean_d <= d + 1e-3 * d {
            return Err(SpringError::MeanDiameterTooSmall {
                mean_diameter_mm: mean_d,
                wire_diameter_mm: d,
            });
        }

        let working_length_mm = self.working_length_mm();
        let solid_height_mm = self.solid_height_mm();
        let min_working_length_mm = self.min_working_length_mm();
        if !working_length_mm.is_finite() || working_length_mm <= min_working_length_mm {
            return Err(SpringError::CoilBind {
                working_length_mm,
                solid_height_mm,
                min_working_length_mm,
            });
        }
        if free_len <= min_working_length_mm {
            return Err(SpringError::CoilBind {
                working_length_mm: free_len,
                solid_height_mm,
                min_working_length_mm,
            });
        }

        let profile = helix::SpringProfile::from_spec(self);
        let wire_length_mm = profile.analytical_wire_length_mm();
        let analytical_volume_mm3 = profile.analytical_volume_mm3();

        Ok(CoilSpringProperties {
            working_length_mm,
            solid_height_mm,
            min_working_length_mm,
            total_coils: self.total_coils(),
            active_pitch_mm: profile.active_pitch_mm(),
            spring_index: self.spring_index(),
            outer_diameter_mm: self.outer_diameter_mm(),
            inner_diameter_mm: self.inner_diameter_mm(),
            wire_length_mm,
            analytical_volume_mm3,
        })
    }

    /// Analytic active helix centerline curve for this spring at its current working length.
    pub fn active_helix(&self) -> Result<Helix, SpringError> {
        let props = self.validate()?;
        let z_start = match self.end_style {
            SpringEndStyle::Open => {
                let r = self.wire_diameter_mm * 0.5;
                let b = props.active_pitch_mm / std::f64::consts::TAU;
                let mean_r = self.mean_diameter_mm * 0.5;
                let cos_alpha = mean_r / mean_r.hypot(b);
                r * cos_alpha
            }
            SpringEndStyle::ClosedAndGround => props.active_pitch_mm,
        };
        Ok(Helix::new(
            self.mean_diameter_mm * 0.5,
            props.active_pitch_mm,
            self.active_coils,
            z_start,
            self.right_handed,
        ))
    }
}

/// Minimum fractional clearance above wire diameter per pitch before refusing coil bind.
const COIL_BIND_CLEARANCE_FRACTION: f64 = 0.03;
/// Absolute minimum clearance floor above theoretical solid height (mm).
const COIL_BIND_MIN_CLEARANCE_MM: f64 = 0.05;

/// Derived engineering properties of a validated [`CoilSpringSpec`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoilSpringProperties {
    pub working_length_mm: f64,
    pub solid_height_mm: f64,
    pub min_working_length_mm: f64,
    pub total_coils: f64,
    pub active_pitch_mm: f64,
    pub spring_index: f64,
    pub outer_diameter_mm: f64,
    pub inner_diameter_mm: f64,
    pub wire_length_mm: f64,
    pub analytical_volume_mm3: f64,
}

/// Structured domain refusal returned when a coil spring specification is physically invalid.
#[derive(Clone, Debug, PartialEq)]
pub enum SpringError {
    /// A numeric dimension or turn count violates its geometric bounds.
    InvalidDimension {
        parameter: &'static str,
        value: f64,
        reason: &'static str,
    },
    /// Mean coil diameter does not strictly exceed wire diameter (`D <= d`), causing axis collision.
    MeanDiameterTooSmall {
        mean_diameter_mm: f64,
        wire_diameter_mm: f64,
    },
    /// Working length reaches or falls below solid height + inter-coil clearance guard.
    CoilBind {
        working_length_mm: f64,
        solid_height_mm: f64,
        min_working_length_mm: f64,
    },
    /// Underlying kernel construction or topology validation failure.
    Kernel(KernelError),
}

impl fmt::Display for SpringError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimension {
                parameter,
                value,
                reason,
            } => write!(f, "invalid coil spring `{parameter}` ({value}): {reason}"),
            Self::MeanDiameterTooSmall {
                mean_diameter_mm,
                wire_diameter_mm,
            } => write!(
                f,
                "invalid coil spring geometry: mean_diameter ({mean_diameter_mm:.3} mm) must \
                 strictly exceed wire_diameter ({wire_diameter_mm:.3} mm)"
            ),
            Self::CoilBind {
                working_length_mm,
                solid_height_mm,
                min_working_length_mm,
            } => write!(
                f,
                "coil bind refused: compressed length {working_length_mm:.3} mm is at or below \
                 solid height {solid_height_mm:.3} mm (minimum working length \
                 {min_working_length_mm:.3} mm)"
            ),
            Self::Kernel(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for SpringError {}

impl From<KernelError> for SpringError {
    fn from(err: KernelError) -> Self {
        Self::Kernel(err)
    }
}

/// Build an exact, validated, watertight B-Rep helical coil spring solid along `+Z` (`z in [0, L]`).
pub fn build_coil_spring(spec: &CoilSpringSpec, tolerance: Tolerance) -> Result<Body, SpringError> {
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(SpringError::Kernel(KernelError::Degenerate {
            what: "tolerance must be positive and finite",
        }));
    }
    let _props = spec.validate()?;
    brep::build_spring_body(spec, tolerance)
}

/// Build a helical coil spring, mapping domain errors into [`KernelError`] when required by
/// generic kernel callers.
pub fn build_coil_spring_body(
    spec: &CoilSpringSpec,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    build_coil_spring(spec, tolerance).map_err(|err| match err {
        SpringError::Kernel(k) => k,
        other => KernelError::unsupported(crate::capability::Capability::Sweep, other.to_string()),
    })
}
