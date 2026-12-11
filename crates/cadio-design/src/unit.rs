//! Lengths carry their unit in the type, so a conversion is a decision rather than a guess.

use std::fmt;
use std::marker::PhantomData;
use std::ops::{Add, Sub};

/// One of the units the document format states.
pub trait Unit: Copy {
    /// How many millimetres one of this unit is.
    const MILLIMETRES: f64;
    /// How the unit is written.
    const SYMBOL: &'static str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Millimetre;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Centimetre;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metre;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inch;

impl Unit for Millimetre {
    const MILLIMETRES: f64 = 1.0;
    const SYMBOL: &'static str = "mm";
}
impl Unit for Centimetre {
    const MILLIMETRES: f64 = 10.0;
    const SYMBOL: &'static str = "cm";
}
impl Unit for Metre {
    const MILLIMETRES: f64 = 1000.0;
    const SYMBOL: &'static str = "m";
}
impl Unit for Inch {
    const MILLIMETRES: f64 = 25.4;
    const SYMBOL: &'static str = "in";
}

/// A length, held in the unit of its type parameter.
///
/// Addition is defined for one unit only: two lengths in different units are a compile
/// error rather than a silent conversion, and `to` is the one way to cross.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Length<U: Unit> {
    value: f64,
    unit: PhantomData<U>,
}

impl<U: Unit> Length<U> {
    /// A length in `U`, for code that already knows the unit.
    pub const fn new(value: f64) -> Self {
        Self {
            value,
            unit: PhantomData,
        }
    }

    /// The number in this length's own unit.
    pub const fn value(self) -> f64 {
        self.value
    }

    /// The same length in another unit.
    pub const fn to<V: Unit>(self) -> Length<V> {
        Length {
            value: self.value * U::MILLIMETRES / V::MILLIMETRES,
            unit: PhantomData,
        }
    }

    /// This length in millimetres, which is what a record states.
    pub const fn millimetres(self) -> f64 {
        self.value * U::MILLIMETRES
    }

    /// The number this length is written as in `units`, which is what a record carries.
    pub fn in_unit(self, units: cadio_model::Unit) -> f64 {
        let millimetres = self.millimetres();
        match units {
            cadio_model::Unit::Millimetre => millimetres,
            cadio_model::Unit::Centimetre => millimetres / 10.0,
            cadio_model::Unit::Metre => millimetres / 1000.0,
            cadio_model::Unit::Inch => millimetres / 25.4,
        }
    }

    /// Whether two lengths agree within `tolerance` millimetres.
    pub fn is_close(self, other: Self, tolerance: f64) -> bool {
        (self.millimetres() - other.millimetres()).abs() <= tolerance
    }
}

impl<U: Unit> Add for Length<U> {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self::new(self.value + other.value)
    }
}

impl<U: Unit> Sub for Length<U> {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self::new(self.value - other.value)
    }
}

impl<U: Unit> fmt::Display for Length<U> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.value, U::SYMBOL)
    }
}

/// A length in millimetres.
pub const fn mm(value: f64) -> Length<Millimetre> {
    Length::new(value)
}

/// A length in centimetres.
pub const fn centimetres(value: f64) -> Length<Centimetre> {
    Length::new(value)
}

/// A length in metres.
pub const fn metres(value: f64) -> Length<Metre> {
    Length::new(value)
}

/// A length in inches.
pub const fn inches(value: f64) -> Length<Inch> {
    Length::new(value)
}
