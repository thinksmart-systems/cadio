//! Curve definitions an edge can lie on.

use crate::geometry::{Point3, Vector3};
use crate::nurbs;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum CurveDef {
    Line {
        origin: Point3,
        direction: Vector3,
        length: f64,
    },
    /// A circular arc, with the full circle as the case where `span` is a whole turn.
    ///
    /// The span is carried rather than inferred from the endpoints: a profile arc and a
    /// hole's rim can share endpoints and still be different curves, and the sweep is
    /// also what a lateral face's area and the mass properties integrate over.
    Circle {
        centre: Point3,
        normal: Vector3,
        radius: f64,
        /// Where the arc starts, in radians in the circle's own plane.
        start: f64,
        /// Signed sweep in radians; negative runs the other way round.
        span: f64,
    },
    /// The quartic where two equal-radius cylinders with perpendicular axes meet: the seam that
    /// trims a rounded corner.
    ///
    /// Its parameter is the angle round the *first* cylinder, because that is the coordinate the
    /// quartic is solved in: put a point of the first cylinder on the second and you get a
    /// quadratic in the distance along the first, so the point at each angle is solved rather
    /// than searched. `branch` picks which of the two solutions.
    /// A rational B-spline curve: what a translator states for an edge that is not a line, a circle or an
    /// ellipse — and what the quartic seam of two equal-radius cylinders is.
    Nurbs(nurbs::NurbsCurve),
    CylinderSeam {
        first_origin: Point3,
        first_axis: Vector3,
        second_origin: Point3,
        second_axis: Vector3,
        radius: f64,
        branch: bool,
        /// Where the seam starts round the first cylinder, and how far it runs.
        start: f64,
        span: f64,
    },
    /// An elliptical arc: what a plane cutting a cylinder obliquely produces.
    ///
    /// The major axis direction is carried rather than derived, because an ellipse with equal
    /// axes is a circle and the direction would be arbitrary — and because a STEP file states
    /// it, so a round trip has to keep it.
    Ellipse {
        centre: Point3,
        normal: Vector3,
        /// A unit vector along the major axis, inside the ellipse's plane.
        x_axis: Vector3,
        major: f64,
        minor: f64,
        /// Where the arc starts, in the ellipse's own parameter.
        start: f64,
        /// Signed sweep in the same parameter; a whole turn is a closed ellipse.
        span: f64,
    },
}

impl CurveDef {
    pub fn line(start: Point3, end: Point3) -> Self {
        let direction = (end - start)
            .normalized()
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        CurveDef::Line {
            origin: start,
            direction,
            length: start.distance(end),
        }
    }

    pub fn circle(centre: Point3, normal: Vector3, radius: f64) -> Self {
        CurveDef::Circle {
            centre,
            normal: normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0)),
            radius,
            start: 0.0,
            span: std::f64::consts::TAU,
        }
    }

    /// The in-plane basis an arc's angles are measured in, derived from its normal.
    ///
    /// One definition for the model, the display and the mass properties: an arc's
    /// start angle is meaningless without the basis it is measured in, and two of them
    /// would put the same arc in two places.
    ///
    /// Note that for `normal = (0, 0, 1)`, this returns `u = (0, 1, 0)` (`+Y`) and
    /// `v = (-1, 0, 0)` (`-X`), rotated +90° CCW relative to standard `+X` polar angles
    /// (`Placement::polar`). Callers defining circular sweep arcs in `+X`-referenced
    /// polar coordinates should pass `x_axis: Some([1.0, 0.0, 0.0])` on
    /// `SweepCurve::Circle` (or use `SweepCurve::arc_xy`).
    pub fn basis(normal: Vector3) -> (Vector3, Vector3) {
        let normal = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        let helper = if normal.x.abs() < 0.9 {
            Vector3::new(1.0, 0.0, 0.0)
        } else {
            Vector3::new(0.0, 1.0, 0.0)
        };
        let u = normal.cross(helper).normalized().unwrap_or(helper);
        let v = normal.cross(u);
        (u, v)
    }

    /// The angle of a point seen from a centre, in that basis.
    pub fn angle_of(centre: Point3, normal: Vector3, point: Point3) -> f64 {
        let (u, v) = CurveDef::basis(normal);
        let d = point - centre;
        d.dot(v).atan2(d.dot(u))
    }

    /// An arc between two points, with its sweep resolved from its direction.
    ///
    /// A caller that has the endpoints should use this rather than computing angles
    /// itself: the sweep is what makes the arc the short way round or the long way,
    /// and only the turn decides that.
    pub fn arc_between(
        centre: Point3,
        normal: Vector3,
        radius: f64,
        from: Point3,
        to: Point3,
        ccw: bool,
    ) -> Self {
        let start = CurveDef::angle_of(centre, normal, from);
        let end = CurveDef::angle_of(centre, normal, to);
        let mut span = end - start;
        if ccw {
            while span <= 0.0 {
                span += std::f64::consts::TAU;
            }
        } else {
            while span >= 0.0 {
                span -= std::f64::consts::TAU;
            }
        }
        CurveDef::arc(centre, normal, radius, start, span)
    }

    /// A circular arc: the same curve as a circle, trimmed to a sweep.
    pub fn arc(centre: Point3, normal: Vector3, radius: f64, start: f64, span: f64) -> Self {
        CurveDef::Circle {
            centre,
            normal: normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0)),
            radius,
            start,
            span,
        }
    }

    /// Whether this curve closes on itself.
    pub fn ellipse(
        centre: Point3,
        normal: Vector3,
        x_axis: Vector3,
        major: f64,
        minor: f64,
    ) -> Self {
        let normal = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        let x_axis = (x_axis - normal * x_axis.dot(normal))
            .normalized()
            .unwrap_or_else(|| CurveDef::basis(normal).0);
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major: major.abs(),
            minor: minor.abs(),
            start: 0.0,
            span: std::f64::consts::TAU,
        }
    }

    /// The point at a parameter on the curve.
    ///
    /// One definition for sampling, display and the boundary integrations: a curve that two of
    /// them evaluate differently is a curve that draws somewhere other than it is.
    pub fn point_at(&self, parameter: f64) -> Point3 {
        // A spline is not `Copy`, and the rest of this function reads the small variants by value. The spline
        // answers first, so the clone below never allocates.
        //
        // `parameter` is **normalised** — every other variant reads it as a fraction of its own span — so a
        // spline's own knot domain has to be mapped onto it. Forwarding the fraction raw would read a curve
        // stated on `[2, 10]` as if it started at 2 and ended at 3.
        if let CurveDef::Nurbs(curve) = self {
            let [low, high] = curve.domain();
            return curve.point_at(low + (high - low) * parameter);
        }
        match self.clone() {
            CurveDef::Nurbs(curve) => {
                let [low, high] = curve.domain();
                curve.point_at(low + (high - low) * parameter)
            }
            CurveDef::Line {
                origin,
                direction,
                length,
            } => Point3::new(
                origin.x + direction.x * length * parameter,
                origin.y + direction.y * length * parameter,
                origin.z + direction.z * length * parameter,
            ),
            CurveDef::Circle {
                centre,
                normal,
                radius,
                start,
                span,
            } => {
                let (u, v) = CurveDef::basis(normal);
                let angle = start + span * parameter;
                centre + u * (radius * angle.cos()) + v * (radius * angle.sin())
            }
            CurveDef::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            } => {
                let y_axis = normal.cross(x_axis);
                let angle = start + span * parameter;
                centre + x_axis * (major * angle.cos()) + y_axis * (minor * angle.sin())
            }
            CurveDef::CylinderSeam {
                first_origin,
                first_axis,
                second_origin,
                second_axis,
                radius,
                branch,
                start,
                span,
            } => {
                let angle = start + span * parameter;
                let (u, v) = CurveDef::basis(first_axis);
                let (sin, cos) = angle.sin_cos();
                let across = u * cos + v * sin;
                let offset = first_origin - second_origin + across * radius;
                let along_first = first_axis.dot(second_axis);
                // |offset + a1 t - a2 (offset + a1 t).a2|² = radius², in t.
                let along_second = offset.dot(second_axis);
                let a = 1.0 - along_first * along_first;
                let b = 2.0 * (offset.dot(first_axis) - along_first * along_second);
                let c = offset.dot(offset) - along_second * along_second - radius * radius;
                if a.abs() <= 1e-12 {
                    return first_origin;
                }
                let discriminant = (b * b - 4.0 * a * c).max(0.0);
                let sign = if branch { 1.0 } else { -1.0 };
                let t = (-b + sign * discriminant.sqrt()) / (2.0 * a);
                first_origin + first_axis * t + across * radius
            }
        }
    }

    pub fn is_closed(&self) -> bool {
        if let CurveDef::Nurbs(curve) = self {
            let [low, high] = curve.domain();
            return curve.point_at(low).distance(curve.point_at(high)) <= 1e-9;
        }
        match self.clone() {
            CurveDef::Nurbs(curve) => {
                let [low, high] = curve.domain();
                curve.point_at(low).distance(curve.point_at(high)) <= 1e-9
            }
            CurveDef::Line { .. } => false,
            CurveDef::Circle { span, .. }
            | CurveDef::Ellipse { span, .. }
            | CurveDef::CylinderSeam { span, .. } => {
                (span.abs() - std::f64::consts::TAU).abs() <= 1e-12
            }
        }
    }
}
