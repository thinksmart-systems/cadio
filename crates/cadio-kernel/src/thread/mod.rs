//! Exact ISO 68-1 metric helical thread B-Rep generator and cosmetic thread specification.
//!
//! Supports both [`ThreadMode::TrueHelical`] (closed manifold NURBS helical ribbons with
//! tapered lead-in/lead-out runout ramps) and [`ThreadMode::Cosmetic`] (lightweight schematic
//! cylindrical shank carrying structured ISO thread metadata).

mod helix;
mod profile;

use cadio_model::{Body, Tolerance};
use serde::{Deserialize, Serialize};

pub use profile::{Handedness, Iso68Profile, ThreadMetadata, ThreadMode, format_iso_designation};

pub(crate) use helix::{
    clamped_cubic_knots as clamped_cubic_knots_pub, eval_all_basis as eval_all_basis_pub,
    invert_basis_matrix as invert_basis_matrix_pub,
};

use crate::error::KernelError;

/// Parametric specification for an ISO 68-1 external metric thread along `+Z` (`z in [0, length_mm]`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThreadSpec {
    /// Nominal major diameter `d` in millimetres (e.g. `10.0` for `M10`).
    pub nominal_diameter_mm: f64,
    /// Axial thread pitch `P` in millimetres (e.g. `1.5` for `M10x1.5`).
    pub pitch_mm: f64,
    /// Axial threaded length `L` in millimetres.
    pub length_mm: f64,
    /// Right-hand (default) or left-hand helix direction.
    pub handedness: Handedness,
    /// Geometry construction mode (`TrueHelical` or `Cosmetic`).
    pub mode: ThreadMode,
    /// Tapered lead-in runout ramp at `z = 0`, in thread turns (`>= 0.0`).
    pub lead_in_turns: f64,
    /// Tapered lead-out runout ramp at `z = length_mm`, in thread turns (`>= 0.0`).
    pub lead_out_turns: f64,
}

impl ThreadSpec {
    /// Construct a right-handed true-helical ISO 68-1 metric thread specification with default
    /// `0.5`-turn lead-in and `0.5`-turn lead-out runout ramps.
    pub fn iso_metric(nominal_diameter_mm: f64, pitch_mm: f64, length_mm: f64) -> Self {
        Self {
            nominal_diameter_mm,
            pitch_mm,
            length_mm,
            handedness: Handedness::Right,
            mode: ThreadMode::TrueHelical,
            lead_in_turns: 0.5,
            lead_out_turns: 0.5,
        }
    }

    /// Set the thread geometry mode (`TrueHelical` vs `Cosmetic`).
    pub fn with_mode(mut self, mode: ThreadMode) -> Self {
        self.mode = mode;
        self
    }

    /// Set the thread handedness (`Right` vs `Left`).
    pub fn with_handedness(mut self, handedness: Handedness) -> Self {
        self.handedness = handedness;
        self
    }

    /// Set the lead-in runout ramp duration in turns (`>= 0.0`).
    pub fn with_lead_in_turns(mut self, turns: f64) -> Self {
        self.lead_in_turns = turns;
        self
    }

    /// Set the lead-out runout ramp duration in turns (`>= 0.0`).
    pub fn with_lead_out_turns(mut self, turns: f64) -> Self {
        self.lead_out_turns = turns;
        self
    }

    /// Validate all geometric bounds and return the derived [`Iso68Profile`].
    pub fn profile(&self) -> Result<Iso68Profile, KernelError> {
        let profile = Iso68Profile::from_metric(self.nominal_diameter_mm, self.pitch_mm)?;
        if !self.length_mm.is_finite() || self.length_mm <= 0.0 {
            return Err(KernelError::Degenerate {
                what: "thread length_mm must be finite and positive",
            });
        }
        if !self.lead_in_turns.is_finite() || self.lead_in_turns < 0.0 {
            return Err(KernelError::Degenerate {
                what: "thread lead_in_turns must be finite and non-negative",
            });
        }
        if !self.lead_out_turns.is_finite() || self.lead_out_turns < 0.0 {
            return Err(KernelError::Degenerate {
                what: "thread lead_out_turns must be finite and non-negative",
            });
        }
        Ok(profile)
    }

    /// Validate specification parameters without building geometry.
    pub fn validate(&self) -> Result<(), KernelError> {
        self.profile().map(|_| ())
    }

    /// Structured thread metadata (`designation`, diameters, handedness, mode).
    pub fn metadata(&self) -> Result<ThreadMetadata, KernelError> {
        let prof = self.profile()?;
        Ok(ThreadMetadata {
            designation: format_iso_designation(self.nominal_diameter_mm, self.pitch_mm),
            nominal_diameter_mm: prof.nominal_diameter_mm,
            pitch_mm: prof.pitch_mm,
            pitch_diameter_mm: prof.pitch_diameter_mm,
            minor_diameter_mm: prof.minor_diameter_mm,
            length_mm: self.length_mm,
            handedness: self.handedness,
            mode: self.mode,
            tolerance_class: "6g".to_owned(),
        })
    }

    /// Runout envelope `w(z) in [0.0, 1.0]` at axial coordinate `z in [0, length_mm]`.
    pub fn runout_envelope(&self, z: f64) -> f64 {
        let l = self.length_mm;
        let l_in = self.lead_in_turns * self.pitch_mm;
        let l_out = self.lead_out_turns * self.pitch_mm;
        let z_clamped = z.clamp(0.0, l);
        let w_in = if l_in > 1e-12 {
            (z_clamped / l_in).min(1.0)
        } else {
            1.0
        };
        let w_out = if l_out > 1e-12 {
            ((l - z_clamped) / l_out).min(1.0)
        } else {
            1.0
        };
        w_in.min(w_out).clamp(0.0, 1.0)
    }

    /// Exact closed-form analytical volume in cubic millimetres.
    ///
    /// - For [`ThreadMode::Cosmetic`]: `pi * (d / 2)^2 * L`.
    /// - For [`ThreadMode::TrueHelical`]: exact axial integral of the ISO 68-1 cross-section area
    ///   over `[0, length_mm]` including linear lead-in and lead-out runout ramps.
    pub fn exact_volume_mm3(&self) -> Result<f64, KernelError> {
        let prof = self.profile()?;
        match self.mode {
            ThreadMode::Cosmetic => {
                let r = prof.major_radius_mm();
                Ok(std::f64::consts::PI * r * r * self.length_mm)
            }
            ThreadMode::TrueHelical => {
                let l = self.length_mm;
                let r1 = prof.minor_radius_mm();
                let h = prof.thread_depth_mm;
                let l_in = self.lead_in_turns * self.pitch_mm;
                let l_out = self.lead_out_turns * self.pitch_mm;
                if l_in + l_out <= l {
                    let int_w = l - 0.5 * (l_in + l_out);
                    let int_w2 = l - (2.0 / 3.0) * (l_in + l_out);
                    Ok(std::f64::consts::PI
                        * (r1 * r1 * l + 0.875 * r1 * h * int_w + (h * h / 3.0) * int_w2))
                } else {
                    // Overlapping ramps form a triangle peaking at `w_peak = l / (l_in + l_out)`.
                    let w_peak = l / (l_in + l_out);
                    let int_w = 0.5 * l * w_peak;
                    let int_w2 = (l / 3.0) * w_peak * w_peak;
                    Ok(std::f64::consts::PI
                        * (r1 * r1 * l + 0.875 * r1 * h * int_w + (h * h / 3.0) * int_w2))
                }
            }
        }
    }

    /// Build the closed manifold B-Rep [`Body`] for this thread specification.
    pub fn build(&self, tolerance: Tolerance) -> Result<Body, KernelError> {
        build_thread(self, tolerance)
    }
}

/// Construct a validated closed manifold B-Rep [`Body`] for an ISO 68-1 external metric thread.
pub fn build_thread(spec: &ThreadSpec, tolerance: Tolerance) -> Result<Body, KernelError> {
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "thread tolerance must be finite and positive",
        });
    }
    let profile = spec.profile()?;
    match spec.mode {
        ThreadMode::Cosmetic => helix::build_cosmetic(spec, tolerance),
        ThreadMode::TrueHelical => helix::build_true_helical(spec, &profile, tolerance),
    }
}
