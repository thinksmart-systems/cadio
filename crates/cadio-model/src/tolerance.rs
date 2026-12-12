//! How closely a body claims to agree with its own definitions.
//!
//! Tolerance travels with the body rather than sitting in a global: a model in
//! metres and the same model in millimetres must behave identically, so every
//! number here is relative to the body's size.

use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    /// How far a computed point may be from the exact surface or curve.
    pub linear: f64,
    /// How far a computed direction may be from the exact one, in radians.
    pub angular: f64,
    /// The smallest feature the model claims to represent.
    pub resolution: f64,
}

impl Tolerance {
    /// A tolerance for a body of this size: 1e-7 relative, which keeps a
    /// millimetre-scale part exact to well below any manufacturing need while
    /// staying above f64 noise for a metre-scale one.
    pub fn for_scale(scale: f64) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let tol = Self {
            linear: 1e-7 * scale,
            angular: 1e-9,
            resolution: 1e-4 * scale,
        };
        debug_assert!(
            tol.linear.is_finite()
                && tol.linear > 0.0
                && tol.angular > 0.0
                && tol.linear < tol.resolution,
            "Tolerance::for_scale must maintain linear < resolution > 0"
        );
        tol
    }

    /// A tolerance a model states explicitly, as a file may carry one.
    ///
    /// Returns `None` for anything that is not a usable bound, so a file that carries
    /// nonsense is refused rather than accepted with a tolerance that means nothing.
    pub fn stated(linear: f64, angular: f64, resolution: f64) -> Option<Self> {
        let usable = |value: f64, limit: f64| value.is_finite() && value > 0.0 && value < limit;
        if usable(linear, f64::MAX)
            && usable(angular, std::f64::consts::PI)
            && usable(resolution, f64::MAX)
        {
            let tol = Self {
                linear,
                angular,
                resolution,
            };
            debug_assert!(
                tol.linear > 0.0 && tol.angular > 0.0 && tol.resolution > 0.0,
                "Tolerance::stated components must be strictly positive"
            );
            Some(tol)
        } else {
            None
        }
    }

    /// A quarter turn, for tests that need an angular bound they can read.
    pub fn quarter_turn() -> f64 {
        PI * 0.5
    }
}

impl Default for Tolerance {
    fn default() -> Self {
        Self::for_scale(1.0)
    }
}
