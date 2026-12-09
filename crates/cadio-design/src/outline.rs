//! An outline is open until it closes, and only a closed one is a profile.

use std::marker::PhantomData;

use crate::body::Plate;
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
pub struct Profile<S> {
    points: Vec<[f64; 2]>,
    state: PhantomData<S>,
}

impl Profile<Open> {
    /// An outline from its points, taken in order.
    pub fn from_points(points: impl IntoIterator<Item = [f64; 2]>) -> Self {
        Self {
            points: points.into_iter().collect(),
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
            state: PhantomData,
        })
    }
}

impl Profile<Closed> {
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
