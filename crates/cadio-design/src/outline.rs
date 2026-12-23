//! An outline is open until it closes, and only a closed one is a profile.

use std::marker::PhantomData;

use crate::body::Plate;
use crate::sketch::IntoMm;
use crate::unit::{Length, Millimetre};

/// The state of an outline being drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Open;
/// The state of an outline that closes on itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Closed;

/// An outline that does not close, so it cannot be extruded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenProfile;

/// Points in a plane, in the document's unit.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile<S = Closed> {
    points: Vec<[f64; 2]>,
    circle_radius: Option<f64>,
    inner_radius: Option<f64>,
    state: PhantomData<S>,
}

impl Profile<Open> {
    /// An outline from its points, taken in order.
    pub fn from_points(points: impl IntoIterator<Item = [f64; 2]>) -> Self {
        Self {
            points: points.into_iter().collect(),
            circle_radius: None,
            inner_radius: None,
            state: PhantomData,
        }
    }

    /// The points written so far.
    pub fn points(&self) -> &[[f64; 2]] {
        &self.points
    }

    /// Close the loop, which is what makes it a profile.
    ///
    /// A loop needs three corners and no repeated corner: the closing segment is implied, so
    /// a repeated last point would make a zero-length segment. Whether the loop crosses
    /// itself is the kernel's check, because that is geometry.
    pub fn close(self) -> Result<Profile<Closed>, OpenProfile> {
        if self.points.len() < 3 {
            return Err(OpenProfile);
        }
        for pair in self.points.windows(2) {
            if pair[0] == pair[1] {
                return Err(OpenProfile);
            }
        }
        if self.points.first() == self.points.last() {
            return Err(OpenProfile);
        }
        Ok(Profile {
            points: self.points,
            circle_radius: None,
            inner_radius: None,
            state: PhantomData,
        })
    }
}

impl Profile<Closed> {
    /// A closed circular profile centered at the origin with the given `radius`.
    ///
    /// Can be passed directly to [`crate::Part::sweep`] without creating a helper sketch.
    pub fn circle(radius: impl IntoMm) -> Self {
        Self {
            points: Vec::new(),
            circle_radius: Some(radius.into_mm()),
            inner_radius: None,
            state: PhantomData,
        }
    }

    /// A closed hollow annular profile centered at the origin with `outer_radius` and `inner_radius`.
    ///
    /// Can be passed directly to [`crate::Part::sweep`] or [`crate::Part::sweep_with`] to build
    /// a watertight hollow curved pipe without creating a helper sketch.
    pub fn annulus(outer_radius: impl IntoMm, inner_radius: impl IntoMm) -> Self {
        Self {
            points: Vec::new(),
            circle_radius: Some(outer_radius.into_mm()),
            inner_radius: Some(inner_radius.into_mm()),
            state: PhantomData,
        }
    }

    /// Radius when this profile was created with [`Profile::circle`].
    pub fn circle_radius(&self) -> Option<f64> {
        if self.inner_radius.is_none() {
            self.circle_radius
        } else {
            None
        }
    }

    /// `(outer_radius, inner_radius)` when this profile was created with [`Profile::annulus`].
    pub fn annulus_radii(&self) -> Option<(f64, f64)> {
        self.circle_radius.zip(self.inner_radius)
    }

    /// The corners of the loop, in order.
    pub fn points(&self) -> &[[f64; 2]] {
        &self.points
    }

    /// Sweep the closed loop into a plate.
    ///
    /// `extrude` lives on the closed state alone, so an outline that does not close has no
    /// extrusion to call: the refusal is a missing method rather than a runtime message.
    pub fn extrude(self, thickness: Length<Millimetre>) -> Plate {
        Plate::new(self.points, thickness.value())
    }
}
