//! A value with a tolerance, so a tolerance stack is arithmetic the compiler can check.

/// A nominal value and the tolerance it holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    pub low: f64,
    pub high: f64,
}

impl Interval {
    /// A value with a symmetric tolerance, in millimetres.
    pub const fn new(value: f64, tolerance: f64) -> Self {
        Self {
            low: value - tolerance,
            high: value + tolerance,
        }
    }

    /// A value with no tolerance.
    pub const fn exact(value: f64) -> Self {
        Self {
            low: value,
            high: value,
        }
    }

    /// The worst case of adding two intervals: the low ends add, and so do the high ends.
    pub const fn plus(self, other: Self) -> Self {
        Self {
            low: self.low + other.low,
            high: self.high + other.high,
        }
    }

    /// The smallest value the interval can take.
    pub const fn lowest(self) -> f64 {
        self.low
    }

    /// The largest value the interval can take.
    pub const fn highest(self) -> f64 {
        self.high
    }

    /// Whether every value in the interval is at most `bound`.
    pub const fn within(self, bound: f64) -> bool {
        self.high <= bound
    }

    /// Whether the two intervals share a value.
    pub const fn overlaps(self, other: Self) -> bool {
        self.low <= other.high && other.low <= self.high
    }
}
