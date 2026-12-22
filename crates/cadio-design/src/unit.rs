//! Lengths carry their unit in the type, so a conversion is a decision rather than a guess.

use std::fmt;
use std::marker::PhantomData;
use std::ops::{Add, Div, Mul, Neg, Sub};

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
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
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
        self.millimetres() / units.millimetres_per_unit()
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

impl<U: Unit> Neg for Length<U> {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.value)
    }
}

impl<U: Unit> Mul<f64> for Length<U> {
    type Output = Self;
    fn mul(self, rhs: f64) -> Self {
        Self::new(self.value * rhs)
    }
}

impl<U: Unit> Mul<Length<U>> for f64 {
    type Output = Length<U>;
    fn mul(self, rhs: Length<U>) -> Length<U> {
        Length::new(self * rhs.value)
    }
}

impl<U: Unit> Div<f64> for Length<U> {
    type Output = Self;
    fn div(self, rhs: f64) -> Self {
        Self::new(self.value / rhs)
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

/// An angle, stored canonically in degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct Angle {
    degrees: f64,
}

impl Angle {
    /// Construct an angle from degrees.
    pub const fn degrees(degrees: f64) -> Self {
        Self { degrees }
    }

    /// Construct an angle from radians.
    pub fn radians(radians: f64) -> Self {
        Self {
            degrees: radians.to_degrees(),
        }
    }

    /// Angle value in degrees.
    pub const fn to_degrees(self) -> f64 {
        self.degrees
    }

    /// Angle value in radians.
    pub fn to_radians(self) -> f64 {
        self.degrees.to_radians()
    }

    /// Sine of this angle.
    pub fn sin(self) -> f64 {
        self.to_radians().sin()
    }

    /// Cosine of this angle.
    pub fn cos(self) -> f64 {
        self.to_radians().cos()
    }

    /// Tangent of this angle.
    pub fn tan(self) -> f64 {
        self.to_radians().tan()
    }

    /// Sine and cosine of this angle.
    pub fn sin_cos(self) -> (f64, f64) {
        self.to_radians().sin_cos()
    }

    /// Absolute value of this angle.
    pub fn abs(self) -> Self {
        Self {
            degrees: self.degrees.abs(),
        }
    }
}

impl Add for Angle {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::degrees(self.degrees + rhs.degrees)
    }
}

impl Sub for Angle {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::degrees(self.degrees - rhs.degrees)
    }
}

impl Neg for Angle {
    type Output = Self;
    fn neg(self) -> Self {
        Self::degrees(-self.degrees)
    }
}

impl Mul<f64> for Angle {
    type Output = Self;
    fn mul(self, rhs: f64) -> Self {
        Self::degrees(self.degrees * rhs)
    }
}

impl Mul<Angle> for f64 {
    type Output = Angle;
    fn mul(self, rhs: Angle) -> Angle {
        Angle::degrees(self * rhs.degrees)
    }
}

impl Div<f64> for Angle {
    type Output = Self;
    fn div(self, rhs: f64) -> Self {
        Self::degrees(self.degrees / rhs)
    }
}

impl fmt::Display for Angle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}deg", self.degrees)
    }
}

/// An angle in degrees.
pub const fn deg(degrees: f64) -> Angle {
    Angle::degrees(degrees)
}

/// An angle in radians.
pub fn rad(radians: f64) -> Angle {
    Angle::radians(radians)
}

/// Scalar degree value accepted by placement and rotation builders (`f64` or [`Angle`]).
pub trait IntoDeg {
    fn into_deg(self) -> f64;
}

impl IntoDeg for f64 {
    fn into_deg(self) -> f64 {
        self
    }
}

impl IntoDeg for Angle {
    fn into_deg(self) -> f64 {
        self.to_degrees()
    }
}

/// Ergonomic postfix length constructors on `f64` (e.g. `38.6.mm()`).
pub trait LengthExt {
    fn mm(self) -> Length<Millimetre>;
    fn cm(self) -> Length<Centimetre>;
    fn m(self) -> Length<Metre>;
    fn inch(self) -> Length<Inch>;
}

impl LengthExt for f64 {
    fn mm(self) -> Length<Millimetre> {
        mm(self)
    }

    fn cm(self) -> Length<Centimetre> {
        centimetres(self)
    }

    fn m(self) -> Length<Metre> {
        metres(self)
    }

    fn inch(self) -> Length<Inch> {
        inches(self)
    }
}

/// Ergonomic postfix angle constructors on `f64` (e.g. `72.0.deg()`).
pub trait AngleExt {
    fn deg(self) -> Angle;
    fn rad(self) -> Angle;
}

impl AngleExt for f64 {
    fn deg(self) -> Angle {
        deg(self)
    }

    fn rad(self) -> Angle {
        rad(self)
    }
}
