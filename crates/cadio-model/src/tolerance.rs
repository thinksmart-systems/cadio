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
    linear: f64,
    /// How far a computed direction may be from the exact one, in radians.
    angular: f64,
    /// The smallest feature the model claims to represent.
    resolution: f64,
}

impl Tolerance {
    /// How far a computed point may be from the exact surface or curve.
    pub const fn linear(self) -> f64 {
        self.linear
    }

    /// How far a computed direction may be from the exact one, in radians.
    pub const fn angular(self) -> f64 {
        self.angular
    }

    /// The smallest feature the model claims to represent.
    pub const fn resolution(self) -> f64 {
        self.resolution
    }

    /// A tolerance for a body of this size: 1e-7 relative, which keeps a
    /// millimetre-scale part exact to well below any manufacturing need while
    /// staying above f64 noise for a metre-scale one.
    pub fn for_scale(scale: f64) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        Self {
            linear: 1e-7 * scale,
            angular: 1e-9,
            resolution: 1e-4 * scale,
        }
    }

    /// A tolerance a model states explicitly, as a file may carry one.
    ///
    /// Returns `None` for anything that is not a usable bound, so a file that carries
    /// nonsense is refused rather than accepted with a tolerance that means nothing.
    pub const fn stated(linear: f64, angular: f64, resolution: f64) -> Option<Self> {
        if linear.is_finite()
            && linear > 0.0
            && linear < f64::MAX
            && angular.is_finite()
            && angular > 0.0
            && angular < PI
            && resolution.is_finite()
            && resolution > 0.0
            && resolution < f64::MAX
        {
            Some(Self {
                linear,
                angular,
                resolution,
            })
        } else {
            None
        }
    }

    /// Return a copy with `linear` replaced, or `None` if `linear` violates `Tolerance::stated`.
    pub const fn with_linear(self, linear: f64) -> Option<Self> {
        Self::stated(linear, self.angular, self.resolution)
    }

    /// Return a copy with `angular` replaced, or `None` if `angular` violates `Tolerance::stated`.
    pub const fn with_angular(self, angular: f64) -> Option<Self> {
        Self::stated(self.linear, angular, self.resolution)
    }

    /// Return a copy with `resolution` replaced, or `None` if `resolution` violates `Tolerance::stated`.
    pub const fn with_resolution(self, resolution: f64) -> Option<Self> {
        Self::stated(self.linear, self.angular, resolution)
    }

    /// Replace `linear` if valid, returning `true` when updated.
    pub fn set_linear(&mut self, linear: f64) -> bool {
        if let Some(updated) = self.with_linear(linear) {
            *self = updated;
            true
        } else {
            false
        }
    }

    /// Replace `angular` if valid, returning `true` when updated.
    pub fn set_angular(&mut self, angular: f64) -> bool {
        if let Some(updated) = self.with_angular(angular) {
            *self = updated;
            true
        } else {
            false
        }
    }

    /// Widen `linear` to at least `min_linear` when `min_linear` is valid.
    pub fn widen_linear(&mut self, min_linear: f64) {
        if min_linear > self.linear {
            let _ = self.set_linear(min_linear);
        }
    }

    /// Componentwise maximum of two tolerances (always preserves `Tolerance::stated` invariants).
    pub fn union(self, other: Self) -> Self {
        Self {
            linear: self.linear.max(other.linear),
            angular: self.angular.max(other.angular),
            resolution: self.resolution.max(other.resolution),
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
