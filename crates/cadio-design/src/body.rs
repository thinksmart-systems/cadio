//! A closed outline extrudes into a plate, and only a closed outline does.

/// A plate: a closed outline swept by a thickness.
///
/// The value carries the outline and the thickness; building the body is the kernel's work
/// and lands with lowering. What matters here is that the state is explicit: the only way to
/// hold a `Plate` is to extrude a closed outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Plate {
    points: Vec<[f64; 2]>,
    thickness: f64,
}

impl Plate {
    pub(crate) fn new(points: Vec<[f64; 2]>, thickness: f64) -> Self {
        Self { points, thickness }
    }

    /// The outline's corners, in order.
    pub fn points(&self) -> &[[f64; 2]] {
        &self.points
    }

    /// How far the outline was swept, in the document's unit.
    pub fn thickness(&self) -> f64 {
        self.thickness
    }
}

/// A circle, which extrudes into a cylinder rather than a plate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle {
    radius: crate::unit::Length<crate::unit::Millimetre>,
}

impl Circle {
    pub fn of(radius: crate::unit::Length<crate::unit::Millimetre>) -> Self {
        Self { radius }
    }

    /// Sweep the circle into a cylinder: the second state a sweep can produce.
    pub fn extrude(self, height: crate::unit::Length<crate::unit::Millimetre>) -> Cylinder {
        Cylinder {
            radius: self.radius.value(),
            height: height.value(),
        }
    }
}

/// A cylinder: a circle swept by a height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cylinder {
    radius: f64,
    height: f64,
}

impl Cylinder {
    pub fn radius(&self) -> f64 {
        self.radius
    }

    pub fn height(&self) -> f64 {
        self.height
    }
}
