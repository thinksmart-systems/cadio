//! A coedge's rim as the face that owns it sees it: a curve in the face's own parameter plane.
//!
//! One edge states one curve in space. Seen from a face that ends on it, the same rim states a second
//! curve in *that face's* parameters — `(θ, h)` against a cylinder, `(u, v)` against a patch — and the
//! questions a face asks are questions about that plane: which side carries material, where a trim
//! runs, where a march may seed. None of them can be answered from the rim's shape in space
//! (docs/adr/0037).

use crate::geometry::{Point2, Point3, Vector2};
use crate::nurbs::{NurbsCurve, NurbsError};
use serde::{Deserialize, Serialize};

/// A rim as the face that owns it sees it.
///
/// Every variant is read over the **normalised** parameter `t in [0.0, 1.0]`, the same convention
/// `CurveDef::point_at` uses, and it runs the same way as its edge: a coedge marked `Reversed` reads
/// this curve backwards exactly as it reads its edge backwards. There is no interval field — the
/// coedge *is* the trim, and the trim is the unit interval.
///
/// A periodic surface stores its coordinates **unwrapped**: the rim of a cylinder that crosses the
/// seam runs from `u = 0.75 τ` to `u = 1.25 τ`, not from `4.712` back to `0.0`. Wrapping is a display
/// question, and a pcurve that wrapped would make a rim's span ambiguous (docs/adr/0037).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum PCurve {
    /// A straight run between two points of the parameter plane.
    Line2 { from: Point2, to: Point2 },
    /// A circular arc; `span` is signed in radians, so a negative one runs the other way round.
    Circle2 {
        centre: Point2,
        radius: f64,
        /// Where the arc starts, in the parameter plane's own angle.
        start: f64,
        /// Signed sweep in radians; a whole turn is `τ`.
        span: f64,
    },
    /// An elliptical arc. `x_axis` is the **unit** direction of the major axis in the parameter plane,
    /// carried rather than derived, because an ellipse of equal axes would leave it arbitrary.
    Ellipse2 {
        centre: Point2,
        x_axis: Vector2,
        major: f64,
        minor: f64,
        /// Where the arc starts, in the ellipse's own parameter.
        start: f64,
        /// Signed sweep in the same parameter.
        span: f64,
    },
    /// A rational B-spline stated in the parameter plane.
    Nurbs2(NurbsCurve2),
}

impl PCurve {
    /// The point at `t in [0.0, 1.0]`, on the same terms as `CurveDef::point_at`: a spline clamps to its
    /// own knot domain.
    pub fn point_at(&self, t: f64) -> Point2 {
        match self {
            // The ends are the trim's own vertices, so they are answered as stated rather than through
            // the interpolation, which can land an ulp away from them.
            PCurve::Line2 { from, to } => {
                if t <= 0.0 {
                    *from
                } else if t >= 1.0 {
                    *to
                } else {
                    Point2::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t)
                }
            }
            PCurve::Circle2 {
                centre,
                radius,
                start,
                span,
            } => {
                let angle = start + span * t;
                Point2::new(
                    centre.x + radius * angle.cos(),
                    centre.y + radius * angle.sin(),
                )
            }
            PCurve::Ellipse2 {
                centre,
                x_axis,
                major,
                minor,
                start,
                span,
            } => {
                // The minor axis is the major one turned a quarter turn, the same right-hand rule
                // `CurveDef::Ellipse` applies through its surface normal.
                let y_axis = Vector2::new(-x_axis.y, x_axis.x);
                let (sin, cos) = (start + span * t).sin_cos();
                Point2::new(
                    centre.x + x_axis.x * major * cos + y_axis.x * minor * sin,
                    centre.y + x_axis.y * major * cos + y_axis.y * minor * sin,
                )
            }
            PCurve::Nurbs2(curve) => curve.point_at(t),
        }
    }
}

/// A rational B-spline curve in a face's parameter plane: what a trim states where the rim is not a
/// line, an arc or an ellipse.
///
/// The same data a 3D `NurbsCurve` carries, one dimension down, and the same evaluator answers it —
/// see [`NurbsCurve2::point_at`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct NurbsCurve2 {
    pub degree: usize,
    /// Control points, `control[i]`.
    pub control: Vec<Point2>,
    /// Weights, one per control point, each strictly positive.
    pub weights: Vec<f64>,
    /// Knot vector: `control.len() + degree + 1` non-decreasing values.
    pub knots: Vec<f64>,
}

impl NurbsCurve2 {
    /// A curve, validated: a reader's constructor, so a malformed spline is refused as a value rather
    /// than becoming one that panics on its first evaluation.
    pub fn new(
        degree: usize,
        control: Vec<Point2>,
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
        self.as_curve().validate()
    }

    /// The curve's own knot domain, from its first to its last useful knot.
    pub fn domain(&self) -> [f64; 2] {
        [
            self.knots[self.degree],
            self.knots[self.knots.len() - self.degree - 1],
        ]
    }

    /// The point at `t in [0.0, 1.0]`, remapped onto the curve's own knot domain the way
    /// `CurveDef::point_at` remaps a spline: a curve stated on `[2, 5]` reads `t = 0.5` at knot `3.5`.
    ///
    /// shortcut: a 2D query builds a 3D view of the same curve and lets the one rational de Boor
    /// evaluator answer it, so a plane and a space spline cannot disagree; share the inner loop if a
    /// pcurve ever lands in a march's hot path.
    pub fn point_at(&self, t: f64) -> Point2 {
        let [low, high] = self.domain();
        let point = self.as_curve().point_at(low + (high - low) * t);
        Point2::new(point.x, point.y)
    }

    /// The same curve lifted into the plane `z = 0`, for the 3D evaluator and validator.
    fn as_curve(&self) -> NurbsCurve {
        NurbsCurve {
            degree: self.degree,
            control: self
                .control
                .iter()
                .map(|point| Point3::new(point.x, point.y, 0.0))
                .collect(),
            weights: self.weights.clone(),
            knots: self.knots.clone(),
        }
    }
}
