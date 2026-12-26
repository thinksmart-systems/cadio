//! Where a part sits in the design.
//!
//! A design states two things about a part: its shape, in the part's own coordinates, and
//! where that shape sits. This is the second. A part with no placement sits at the origin, so
//! a source that never says where a part is behaves the way it always did.
//!
//! `cadio_model::OccurrencePlacement` is the model's own statement of a placed occurrence,
//! including its angles. This type carries the two a design source writes today — a translation
//! and a turn about z, which is the rotation a panel, a board or a lid needs.

use crate::sketch::IntoMm;
use crate::unit::{IntoDeg, Length, Millimetre};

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

    /// A part shifted along X from the origin.
    pub fn at_x(x: impl IntoMm) -> Self {
        Self {
            offset: [clean_zero(x.into_mm()), 0.0, 0.0],
            ..Self::origin()
        }
    }

    /// A part shifted along Y from the origin.
    pub fn at_y(y: impl IntoMm) -> Self {
        Self {
            offset: [0.0, clean_zero(y.into_mm()), 0.0],
            ..Self::origin()
        }
    }

    /// A part shifted along Z from the origin.
    pub fn at_z(z: impl IntoMm) -> Self {
        Self {
            offset: [0.0, 0.0, clean_zero(z.into_mm())],
            ..Self::origin()
        }
    }

    /// A part shifted in the XY plane at `z = 0`.
    pub fn at_xy(x: impl IntoMm, y: impl IntoMm) -> Self {
        Self {
            offset: [clean_zero(x.into_mm()), clean_zero(y.into_mm()), 0.0],
            ..Self::origin()
        }
    }

    /// A part placed at polar coordinates `(radius * cos(angle), radius * sin(angle), z)`.
    pub fn polar(radius: impl IntoMm, angle: impl IntoDeg, z: impl IntoMm) -> Self {
        let r = radius.into_mm();
        let (sa, ca) = angle.into_deg().to_radians().sin_cos();
        Self {
            offset: [
                clean_zero(r * ca),
                clean_zero(r * sa),
                clean_zero(z.into_mm()),
            ],
            ..Self::origin()
        }
    }

    /// The same placement, with the part turned by `degrees` about z before it is moved.
    pub fn turned(self, degrees: impl IntoDeg) -> Self {
        Self {
            turn: degrees.into_deg(),
            ..self
        }
    }

    /// The same placement, with the part tilted by `degrees` about x.
    pub fn tilted(self, degrees: impl IntoDeg) -> Self {
        Self {
            tilt: degrees.into_deg(),
            ..self
        }
    }

    /// The same placement, with the part rolled by `degrees` about y.
    pub fn rolled(self, degrees: impl IntoDeg) -> Self {
        Self {
            roll: degrees.into_deg(),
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

    /// How far the part sits from the origin, in millimetres.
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
            grounded: false,
            flexible: false,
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

    /// The rigid transform that applies `child` first and `parent` afterwards.
    ///
    /// The rotation product and translation match applying `child.transform_point` and then
    /// `parent.transform_point` to every point to within floating-point rounding.
    pub fn compose(parent: impl Into<Placement>, child: impl Into<Placement>) -> Self {
        let parent = parent.into();
        let child = child.into();
        let parent_rot = parent.rotation_matrix();
        let rot = mat_mul(parent_rot, child.rotation_matrix());
        let moved = mat_vec(parent_rot, child.offset);
        let offset = [
            parent.offset[0] + moved[0],
            parent.offset[1] + moved[1],
            parent.offset[2] + moved[2],
        ]
        .map(clean_zero);
        let (turn, tilt, roll) = cadio_model::OccurrencePlacement::angles_from_rotation_matrix(rot);
        Self {
            offset,
            turn: clean_zero(turn),
            tilt: clean_zero(tilt),
            roll: clean_zero(roll),
        }
    }

    /// This placement inside `outer`: the part is placed by `self`, then that is placed by `outer`.
    ///
    /// A nested assembly needs one placement per instance, and the instance is the leaf's own
    /// placement followed by each parent's. The angles compose as a rotation product and the
    /// offset as the point `self`'s translation takes through `outer`.
    pub fn then(&self, outer: &Placement) -> Placement {
        Self::compose(*outer, *self)
    }

    /// Where `outer` puts a point this placement's own coordinates state.
    pub fn offset_of_point(&self, point: [f64; 3]) -> [f64; 3] {
        self.transform_point(point)
    }

    /// Apply this placement to a point in the coordinates of the body it places.
    pub fn transform_point(&self, point: [f64; 3]) -> [f64; 3] {
        let rotated = mat_vec(self.rotation_matrix(), point);
        [
            self.offset[0] + rotated[0],
            self.offset[1] + rotated[1],
            self.offset[2] + rotated[2],
        ]
    }

    /// Apply this placement's rotation to a direction vector.
    pub fn transform_vector(&self, vec: [f64; 3]) -> [f64; 3] {
        mat_vec(self.rotation_matrix(), vec).map(clean_zero)
    }

    /// Inverse rigid transform such that `Placement::compose(self.inverse(), self)` is identity.
    pub fn inverse(&self) -> Self {
        let r = self.rotation_matrix();
        let rt = [
            [r[0][0], r[1][0], r[2][0]],
            [r[0][1], r[1][1], r[2][1]],
            [r[0][2], r[1][2], r[2][2]],
        ];
        let inv_t = mat_vec(rt, self.offset).map(|v| clean_zero(-v));
        let (turn, tilt, roll) = cadio_model::OccurrencePlacement::angles_from_rotation_matrix(rt);
        Self {
            offset: inv_t,
            turn: clean_zero(turn),
            tilt: clean_zero(tilt),
            roll: clean_zero(roll),
        }
    }

    /// `Ry(roll) * Rx(tilt) * Rz(turn)`, the canonical rotation for this placement.
    fn rotation_matrix(&self) -> [[f64; 3]; 3] {
        let (sa, ca) = self.turn.to_radians().sin_cos();
        let (sb, cb) = self.tilt.to_radians().sin_cos();
        let (sg, cg) = self.roll.to_radians().sin_cos();
        [
            [cg * ca + sg * sb * sa, -cg * sa + sg * sb * ca, sg * cb],
            [cb * sa, cb * ca, -sb],
            [-sg * ca + cg * sb * sa, sg * sa + cg * sb * ca, cg * cb],
        ]
    }
}

impl From<&Placement> for Placement {
    fn from(placement: &Placement) -> Self {
        *placement
    }
}

fn mat_mul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for row in 0..3 {
        for col in 0..3 {
            out[row][col] = (0..3).map(|k| a[row][k] * b[k][col]).sum();
        }
    }
    out
}

fn mat_vec(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn clean_zero(value: f64) -> f64 {
    if value.abs() < 1e-12 { 0.0 } else { value }
}
