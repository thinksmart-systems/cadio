//! Where a part sits in the design.
//!
//! A design states two things about a part: its shape, in the part's own coordinates, and
//! where that shape sits. This is the second. A part with no placement sits at the origin, so
//! a source that never says where a part is behaves the way it always did.
//!
//! `cadio_model::OccurrencePlacement` is the model's own statement of a placed occurrence,
//! including its angles. This type carries the two a design source writes today — a translation
//! and a turn about z, which is the rotation a panel, a board or a lid needs.

use crate::unit::{Length, Millimetre};

/// Where a part sits and which way it faces: a spin about z, a tilt about x, a roll about y, and
/// then a translation — the same order `cadio_model::OccurrencePlacement` states.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    offset: [f64; 3],
    /// Degrees about z, counter-clockwise seen from above.
    turn: f64,
    /// Degrees about x, applied after the spin.
    tilt: f64,
    /// Degrees about y, applied after the tilt.
    roll: f64,
}

impl Placement {
    /// The origin: the part where its own coordinates put it.
    pub fn origin() -> Self {
        Self::default()
    }

    /// A part that sits at the stated point.
    pub fn at(x: Length<Millimetre>, y: Length<Millimetre>, z: Length<Millimetre>) -> Self {
        Self {
            offset: [x.value(), y.value(), z.value()],
            ..Self::origin()
        }
    }

    /// The same placement, with the part turned by `degrees` about z before it is moved.
    pub fn turned(self, degrees: f64) -> Self {
        Self {
            turn: degrees,
            ..self
        }
    }

    /// The same placement, with the part tilted by `degrees` about x.
    pub fn tilted(self, degrees: f64) -> Self {
        Self {
            tilt: degrees,
            ..self
        }
    }

    /// The same placement, with the part rolled by `degrees` about y.
    pub fn rolled(self, degrees: f64) -> Self {
        Self {
            roll: degrees,
            ..self
        }
    }

    /// How far the part is turned about z, in degrees.
    pub fn turn(&self) -> f64 {
        self.turn
    }

    /// How far the part is tilted about x, in degrees.
    pub fn tilt(&self) -> f64 {
        self.tilt
    }

    /// How far the part is rolled about y, in degrees.
    pub fn roll(&self) -> f64 {
        self.roll
    }

    /// How far the part sits from the origin, in millimetres.
    /// The body this placement stands: turned about its own origin, then moved.
    ///
    /// The spin, the tilt and the roll are which way the body's own coordinates point; the
    /// translation is where it sits. One function, so a part and an instance of it are placed
    /// by the same rule.
    pub fn apply(&self, body: &cadio_model::Body) -> cadio_model::Body {
        let mut placed = body.clone();
        if self.turn != 0.0 {
            placed = placed.rotated_about(cadio_model::Axis::Z, self.turn);
        }
        if self.tilt != 0.0 {
            placed = placed.rotated_about(cadio_model::Axis::X, self.tilt);
        }
        if self.roll != 0.0 {
            placed = placed.rotated_about(cadio_model::Axis::Y, self.roll);
        }
        if self.offset != [0.0, 0.0, 0.0] {
            placed = placed.translated(self.offset);
        }
        placed
    }

    pub fn offset(&self) -> [f64; 3] {
        self.offset
    }

    pub(crate) fn occurrence(
        self,
        definition: &str,
        quantity: u32,
    ) -> cadio_model::commands::OccurrenceParams {
        let [x, y, z] = self.offset;
        cadio_model::commands::OccurrenceParams {
            definition: definition.to_owned(),
            x,
            y,
            z,
            spin: self.turn,
            tilt: self.tilt,
            roll: self.roll,
            quantity: i64::from(quantity),
            assembly_path: Vec::new(),
            unit: None,
        }
    }

    /// Convert this placement into the model's [`cadio_model::OccurrencePlacement`].
    pub fn to_occurrence_placement(self) -> cadio_model::OccurrencePlacement {
        cadio_model::OccurrencePlacement {
            x: self.offset[0],
            y: self.offset[1],
            z: self.offset[2],
            spin: self.turn,
            tilt: self.tilt,
            roll: self.roll,
        }
    }

    /// Construct a placement from a [`cadio_model::OccurrencePlacement`].
    pub fn from_occurrence_placement(placement: cadio_model::OccurrencePlacement) -> Self {
        Self {
            offset: [placement.x, placement.y, placement.z],
            turn: placement.spin,
            tilt: placement.tilt,
            roll: placement.roll,
        }
    }

    /// This placement inside `outer`: the part is placed by `self`, then that is placed by `outer`.
    ///
    /// A nested assembly needs one placement per instance, and the instance is the leaf's own
    /// placement followed by each parent's. The angles compose as a rotation product and the
    /// offset as the point `self`'s translation takes through `outer`.
    pub fn then(&self, outer: &Placement) -> Placement {
        Self::from_occurrence_placement(
            outer
                .to_occurrence_placement()
                .compose(self.to_occurrence_placement()),
        )
    }

    /// Where `outer` puts a point this placement's own coordinates state.
    pub fn offset_of_point(&self, point: [f64; 3]) -> [f64; 3] {
        let (a, b) = (self.turn.to_radians(), self.tilt.to_radians());
        let g = self.roll.to_radians();
        let (sa, ca, sb, cb, sg, cg) = (a.sin(), a.cos(), b.sin(), b.cos(), g.sin(), g.cos());
        [
            self.offset[0]
                + (cg * ca + sg * sb * sa) * point[0]
                + (-cg * sa + sg * sb * ca) * point[1]
                + sg * cb * point[2],
            self.offset[1] + cb * sa * point[0] + cb * ca * point[1] - sb * point[2],
            self.offset[2]
                + (-sg * ca + cg * sb * sa) * point[0]
                + (sg * sa + cg * sb * ca) * point[1]
                + cg * cb * point[2],
        ]
    }
}
