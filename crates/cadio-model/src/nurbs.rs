//! A rational B-spline surface, as the model states one.
//!
//! The model holds the data and checks its shape; the kernel evaluates it. Keeping the two
//! apart is what lets a surface be persisted, compared and round-tripped without a numerical
//! routine being involved, and lets the evaluator be replaced without touching the format.

use crate::geometry::Point3;
use serde::{Deserialize, Serialize};
use std::fmt;

/// A tensor-product rational B-spline surface.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct NurbsSurface {
    pub degree_u: usize,
    pub degree_v: usize,
    /// Control points, `control[i][j]`: `i` runs along u, `j` along v.
    pub control: Vec<Vec<Point3>>,
    /// Weights, same shape as `control`, each strictly positive.
    pub weights: Vec<Vec<f64>>,
    /// Knot vector along u: `control.len() + degree_u + 1` non-decreasing values.
    pub knots_u: Vec<f64>,
    /// Knot vector along v: `control[0].len() + degree_v + 1` non-decreasing values.
    pub knots_v: Vec<f64>,
}

/// Why a surface is not a well-formed B-spline surface.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum NurbsError {
    /// The control net is empty or ragged.
    ControlNet { rows: usize, columns: usize },
    /// There are not enough control points for the degree asked for.
    TooFewControlPoints { direction: &'static str },
    /// A knot vector does not carry the count its degree and control points require.
    KnotCount {
        direction: &'static str,
        expected: usize,
        found: usize,
    },
    /// A knot vector is not non-decreasing.
    KnotsNotIncreasing { direction: &'static str },
    /// A knot appears more often than its degree allows.
    KnotMultiplicity {
        direction: &'static str,
        knot: f64,
        count: usize,
        limit: usize,
    },

    /// A weight is not a positive finite number.
    Weight { row: usize, column: usize },
    /// A control point is not finite.
    ControlPoint { row: usize, column: usize },
    /// A degree of zero is not a surface.
    Degree,
}

impl fmt::Display for NurbsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NurbsError::ControlNet { rows, columns } => write!(
                formatter,
                "the control net is {rows} by {columns}: a surface needs a rectangle of at \\
                 least two points in each direction"
            ),
            NurbsError::TooFewControlPoints { direction } => write!(
                formatter,
                "there are fewer control points along {direction} than its degree needs"
            ),
            NurbsError::KnotCount {
                direction,
                expected,
                found,
            } => write!(
                formatter,
                "the {direction} knot vector has {found} values and its degree and control \\
                 points need {expected}"
            ),
            NurbsError::KnotsNotIncreasing { direction } => write!(
                formatter,
                "the {direction} knot vector is not non-decreasing"
            ),
            NurbsError::KnotMultiplicity {
                direction,
                knot,
                count,
                limit,
            } => write!(
                formatter,
                "the {direction} knot {knot} appears {count} times; a clamped vector allows \
                 at most {limit} there"
            ),

            NurbsError::Weight { row, column } => write!(
                formatter,
                "the weight at ({row}, {column}) is not a positive finite number"
            ),
            NurbsError::ControlPoint { row, column } => write!(
                formatter,
                "the control point at ({row}, {column}) is not a finite position"
            ),
            NurbsError::Degree => {
                formatter.write_str("a B-spline surface needs a positive degree in both directions")
            }
        }
    }
}

impl std::error::Error for NurbsError {}

/// A rational B-spline **curve**: the same representation the surface carries, in one parameter.
///
/// It exists because a real translator writes curved edges as `B_SPLINE_CURVE_WITH_KNOTS` — the quartic seam
/// where two equal-radius cylinders meet is one — and a model that cannot state a curve cannot read or write
/// the edge it bounds.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct NurbsCurve {
    pub degree: usize,
    /// Control points, `control[i]`.
    pub control: Vec<Point3>,
    /// Weights, one per control point, each strictly positive.
    pub weights: Vec<f64>,
    /// Knot vector: `control.len() + degree + 1` non-decreasing values.
    pub knots: Vec<f64>,
}

impl NurbsCurve {
    /// A curve, validated: the constructor a reader uses so a malformed spline is refused as a value rather
    /// than becoming one that panics on its first evaluation.
    pub fn new(
        degree: usize,
        control: Vec<Point3>,
        weights: Vec<f64>,
        knots: Vec<f64>,
    ) -> Result<Self, NurbsError> {
        let curve = Self {
            degree,
            control,
            weights,
            knots,
        };
        curve.validate()?;
        Ok(curve)
    }

    /// Whether the curve is one the evaluator can answer for.
    pub fn validate(&self) -> Result<(), NurbsError> {
        if self.degree == 0 {
            return Err(NurbsError::Degree);
        }
        let count = self.control.len();
        if count <= self.degree {
            return Err(NurbsError::TooFewControlPoints { direction: "curve" });
        }
        if self.weights.len() != count {
            return Err(NurbsError::ControlNet {
                rows: count,
                columns: self.weights.len(),
            });
        }
        for (index, weight) in self.weights.iter().enumerate() {
            if !(weight.is_finite() && *weight > 0.0) {
                return Err(NurbsError::Weight {
                    row: index,
                    column: 0,
                });
            }
        }
        for (index, point) in self.control.iter().enumerate() {
            if !(point.x.is_finite() && point.y.is_finite() && point.z.is_finite()) {
                return Err(NurbsError::ControlPoint {
                    row: index,
                    column: 0,
                });
            }
        }
        let expected = count + self.degree + 1;
        if self.knots.len() != expected {
            return Err(NurbsError::KnotCount {
                direction: "curve",
                expected,
                found: self.knots.len(),
            });
        }
        if self.knots.windows(2).any(|pair| pair[0] > pair[1]) {
            return Err(NurbsError::KnotsNotIncreasing { direction: "curve" });
        }
        // A domain of no width is a curve of one point, whatever its knots say.
        let [low, high] = self.domain();
        if high <= low {
            return Err(NurbsError::KnotsNotIncreasing { direction: "curve" });
        }
        Ok(())
    }

    /// The curve's own domain: from its first to its last knot.
    pub fn domain(&self) -> [f64; 2] {
        [
            self.knots[self.degree],
            self.knots[self.knots.len() - self.degree - 1],
        ]
    }

    /// Whether every weight is one, which is what a *polynomial* B-spline curve states.
    pub fn is_polynomial(&self) -> bool {
        self.weights
            .iter()
            .all(|weight| (*weight - 1.0).abs() <= f64::EPSILON)
    }

    /// The point at `t`, in the curve's own parameter.
    ///
    /// Rational de Boor, in homogeneous coordinates: the same arithmetic the surface evaluator uses, one
    /// dimension down. A parameter outside the domain is clamped, because a curve states one interval and a
    /// caller asking past it wants its end.
    pub fn point_at(&self, t: f64) -> Point3 {
        curve_point_at(
            &self.control,
            &self.weights,
            &self.knots,
            self.degree,
            t,
            |p| p,
        )
    }
}

/// Rational de Boor in 3D. Lift just the active control points when evaluating a planar curve.
pub(crate) fn curve_point_at<P: Copy>(
    control: &[P],
    weights: &[f64],
    knots: &[f64],
    degree: usize,
    t: f64,
    lift: impl Fn(P) -> Point3,
) -> Point3 {
    const MAX_INLINE_DEGREE: usize = 16;
    let t = t.clamp(knots[degree], knots[knots.len() - degree - 1]);
    let span = find_span(knots, degree, control.len(), t);
    let mut stack = [[0.0_f64; 4]; MAX_INLINE_DEGREE + 1];
    let mut heap = Vec::new();
    let work: &mut [[f64; 4]] = if degree <= MAX_INLINE_DEGREE {
        &mut stack[..=degree]
    } else {
        heap.resize(degree + 1, [0.0; 4]);
        &mut heap
    };
    for (index, slot) in work.iter_mut().enumerate() {
        let control = lift(control[span - degree + index]);
        let weight = weights[span - degree + index];
        *slot = [
            control.x * weight,
            control.y * weight,
            control.z * weight,
            weight,
        ];
    }
    for level in 1..=degree {
        for index in (level..=degree).rev() {
            let at = span - degree + index;
            let weight = knots[at + degree + 1 - level];
            let previous = knots[at];
            let denominator = weight - previous;
            let alpha = if denominator.abs() <= f64::MIN_POSITIVE {
                0.0
            } else {
                (t - previous) / denominator
            };
            let before = work[index - 1];
            let current = work[index];
            for (slot, (low, high)) in work[index].iter_mut().zip(before.iter().zip(current)) {
                *slot = (1.0 - alpha) * low + alpha * high;
            }
        }
    }
    let last = work[degree];
    let weight = if last[3].abs() <= f64::MIN_POSITIVE {
        1.0
    } else {
        last[3]
    };
    Point3::new(last[0] / weight, last[1] / weight, last[2] / weight)
}

/// The knot span containing `t`.
fn find_span(knots: &[f64], degree: usize, count: usize, t: f64) -> usize {
    let low = knots[degree];
    let high = knots[knots.len() - degree - 1];
    if t >= high {
        return count - 1;
    }
    if t <= low {
        return degree;
    }
    let mut low_index = degree;
    let mut high_index = count;
    let mut middle = (low_index + high_index) / 2;
    while t < knots[middle] || t >= knots[middle + 1] {
        if t < knots[middle] {
            high_index = middle;
        } else {
            low_index = middle;
        }
        middle = (low_index + high_index) / 2;
    }
    middle
}

impl NurbsSurface {
    /// A surface, checked before it is stored.
    pub fn new(
        degree_u: usize,
        degree_v: usize,
        control: Vec<Vec<Point3>>,
        weights: Vec<Vec<f64>>,
        knots_u: Vec<f64>,
        knots_v: Vec<f64>,
    ) -> Result<Self, NurbsError> {
        let surface = Self {
            degree_u,
            degree_v,
            control,
            weights,
            knots_u,
            knots_v,
        };
        surface.validate()?;
        Ok(surface)
    }

    pub fn validate(&self) -> Result<(), NurbsError> {
        if self.degree_u == 0 || self.degree_v == 0 {
            return Err(NurbsError::Degree);
        }
        let rows = self.control.len();
        let columns = self.control.first().map(Vec::len).unwrap_or(0);
        if rows < 2 || columns < 2 {
            return Err(NurbsError::ControlNet { rows, columns });
        }
        if self.control.iter().any(|row| row.len() != columns) {
            return Err(NurbsError::ControlNet { rows, columns });
        }
        if self.weights.len() != rows || self.weights.iter().any(|row| row.len() != columns) {
            return Err(NurbsError::ControlNet { rows, columns });
        }
        if rows < self.degree_u + 1 {
            return Err(NurbsError::TooFewControlPoints { direction: "u" });
        }
        if columns < self.degree_v + 1 {
            return Err(NurbsError::TooFewControlPoints { direction: "v" });
        }
        let expected_u = rows + self.degree_u + 1;
        if self.knots_u.len() != expected_u {
            return Err(NurbsError::KnotCount {
                direction: "u",
                expected: expected_u,
                found: self.knots_u.len(),
            });
        }
        let expected_v = columns + self.degree_v + 1;
        if self.knots_v.len() != expected_v {
            return Err(NurbsError::KnotCount {
                direction: "v",
                expected: expected_v,
                found: self.knots_v.len(),
            });
        }
        if self.knots_u.windows(2).any(|pair| pair[0] > pair[1]) {
            return Err(NurbsError::KnotsNotIncreasing { direction: "u" });
        }
        if self.knots_v.windows(2).any(|pair| pair[0] > pair[1]) {
            return Err(NurbsError::KnotsNotIncreasing { direction: "v" });
        }
        check_multiplicity("u", &self.knots_u, self.degree_u)?;
        check_multiplicity("v", &self.knots_v, self.degree_v)?;
        // A clamped vector whose multiplicity is right always leaves an interval: the
        // multiplicity check above is what rules out a domain that is a point.
        let (domain_u, domain_v) = self.domain();
        debug_assert!(domain_u[1] > domain_u[0] && domain_v[1] > domain_v[0]);
        for (row, points) in self.control.iter().enumerate() {
            for (column, point) in points.iter().enumerate() {
                if !point.x.is_finite() || !point.y.is_finite() || !point.z.is_finite() {
                    return Err(NurbsError::ControlPoint { row, column });
                }
                let weight = self.weights[row][column];
                if !weight.is_finite() || weight <= 0.0 {
                    return Err(NurbsError::Weight { row, column });
                }
            }
        }
        Ok(())
    }

    /// The domain of the surface along u and v: the knots at the ends of the useful range.
    pub fn domain(&self) -> ([f64; 2], [f64; 2]) {
        (
            [
                self.knots_u[self.degree_u],
                self.knots_u[self.knots_u.len() - self.degree_u - 1],
            ],
            [
                self.knots_v[self.degree_v],
                self.knots_v[self.knots_v.len() - self.degree_v - 1],
            ],
        )
    }

    /// Whether every weight is one, which is what lets a caller treat it as non-rational.
    pub fn is_polynomial(&self) -> bool {
        self.weights.iter().all(|row| {
            row.iter()
                .all(|weight| (weight - 1.0).abs() <= f64::EPSILON)
        })
    }
}

/// A clamped knot vector repeats its ends up to `degree + 1` times and an interior knot up to
/// `degree`; more than that leaves a zero-length span and a surface that cannot be evaluated
/// across it.
fn check_multiplicity(
    direction: &'static str,
    knots: &[f64],
    degree: usize,
) -> Result<(), NurbsError> {
    let mut index = 0;
    while index < knots.len() {
        let mut end = index + 1;
        while end < knots.len() && (knots[end] - knots[index]).abs() <= f64::EPSILON {
            end += 1;
        }
        let count = end - index;
        let at_the_end = index == 0 || end == knots.len();
        let limit = if at_the_end { degree + 1 } else { degree };
        if count > limit {
            return Err(NurbsError::KnotMultiplicity {
                direction,
                knot: knots[index],
                count,
                limit,
            });
        }
        index = end;
    }
    Ok(())
}
