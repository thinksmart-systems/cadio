//! Exact involute spur and helical gear B-Rep solid generator.
//!
//! Computes exact pitch, base, addendum, and dedendum circles, backlash-adjusted circular tooth
//! thickness, `G1`-tangent circular root fillets, exact cubic NURBS involute flanks, linear
//! helical twist along `+Z`, and optional central bore with DIN 6885 hub keyway.

mod helical;
mod involute;

use cadio_model::{Body, Tolerance};
use serde::{Deserialize, Serialize};

pub use involute::{
    ArcOutline2D, GearGeometry, GearOutline2D, GearSegment2D, KeywaySpec, involute_fn,
    involute_point,
};

use crate::error::KernelError;

/// Parametric specification for an involute spur (`helix_angle_deg == 0`) or helical gear
/// centered on the Z axis over `z in [0, face_width_mm]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GearSpec {
    /// Transverse module `m` in millimetres (`> 0.0`).
    pub module_mm: f64,
    /// Number of teeth `z` (`>= 5`).
    pub teeth: usize,
    /// Transverse pressure angle `alpha` in degrees (`0.0 < alpha < 45.0`, default `20.0`).
    pub pressure_angle_deg: f64,
    /// Helix angle `beta` in degrees (`|beta| < 60.0`; `0.0` for spur gear, `> 0` right-hand, `< 0` left-hand).
    pub helix_angle_deg: f64,
    /// Axial face width `b` in millimetres (`> 0.0`).
    pub face_width_mm: f64,
    /// Profile shift coefficient `x` (dimensionless, default `0.0`).
    pub profile_shift: f64,
    /// Circular backlash `j` at the pitch circle in millimetres (`>= 0.0`, default `0.0`).
    pub backlash_mm: f64,
    /// Root fillet radius `r_f` in millimetres (`>= 0.0`, default `0.2 * module_mm`).
    pub root_fillet_mm: f64,
    /// Optional central bore diameter in millimetres.
    pub bore_diameter_mm: Option<f64>,
    /// Optional DIN 6885 rectangular hub keyway slot cut into the bore.
    pub keyway: Option<KeywaySpec>,
}

impl GearSpec {
    /// Construct a standard 20° pressure-angle involute spur gear specification.
    pub fn spur(module_mm: f64, teeth: usize, face_width_mm: f64) -> Self {
        Self {
            module_mm,
            teeth,
            pressure_angle_deg: 20.0,
            helix_angle_deg: 0.0,
            face_width_mm,
            profile_shift: 0.0,
            backlash_mm: 0.0,
            root_fillet_mm: if module_mm.is_finite() && module_mm > 0.0 {
                0.2 * module_mm
            } else {
                0.0
            },
            bore_diameter_mm: None,
            keyway: None,
        }
    }

    /// Construct a standard 20° pressure-angle involute helical gear specification.
    pub fn helical(module_mm: f64, teeth: usize, face_width_mm: f64, helix_angle_deg: f64) -> Self {
        Self::spur(module_mm, teeth, face_width_mm).with_helix_angle_deg(helix_angle_deg)
    }

    /// Set the transverse pressure angle in degrees (`0 < alpha < 45`).
    pub fn with_pressure_angle_deg(mut self, deg: f64) -> Self {
        self.pressure_angle_deg = deg;
        self
    }

    /// Set the helix angle in degrees (`|beta| < 60`).
    pub fn with_helix_angle_deg(mut self, deg: f64) -> Self {
        self.helix_angle_deg = deg;
        self
    }

    /// Set the dimensionless profile shift coefficient `x`.
    pub fn with_profile_shift(mut self, x: f64) -> Self {
        self.profile_shift = x;
        self
    }

    /// Set the pitch-circle circular backlash `j` in millimetres.
    pub fn with_backlash_mm(mut self, backlash_mm: f64) -> Self {
        self.backlash_mm = backlash_mm;
        self
    }

    /// Set the root fillet radius `r_f` in millimetres.
    pub fn with_root_fillet_mm(mut self, root_fillet_mm: f64) -> Self {
        self.root_fillet_mm = root_fillet_mm;
        self
    }

    /// Set an optional central bore diameter in millimetres.
    pub fn with_bore_diameter_mm(mut self, bore_diameter_mm: f64) -> Self {
        self.bore_diameter_mm = Some(bore_diameter_mm);
        self
    }

    /// Set an optional DIN 6885 rectangular hub keyway (`width_mm`, `depth_mm`).
    pub fn with_keyway(mut self, width_mm: f64, depth_mm: f64) -> Self {
        self.keyway = Some(KeywaySpec::new(width_mm, depth_mm));
        self
    }

    /// Validate parameters and compute all exact derived involute geometry values.
    pub fn geometry(&self) -> Result<GearGeometry, KernelError> {
        GearGeometry::from_spec(self)
    }

    /// Validate parameters without constructing B-Rep topology.
    pub fn validate(&self) -> Result<(), KernelError> {
        self.geometry().map(|_| ())
    }

    /// Build the closed validated manifold B-Rep [`Body`] for this gear specification.
    pub fn build(&self, tolerance: Tolerance) -> Result<Body, KernelError> {
        build_gear(self, tolerance)
    }
}

/// Construct a validated closed manifold B-Rep [`Body`] for an involute spur or helical gear.
pub fn build_gear(spec: &GearSpec, tolerance: Tolerance) -> Result<Body, KernelError> {
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "gear tolerance must be finite and positive",
        });
    }
    let geom = spec.geometry()?;
    helical::build_gear_body(&geom, tolerance)
}
