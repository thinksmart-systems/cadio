//! The plane a profile is drawn on.
//!
//! A profile is two-dimensional and carries no placement of its own, so the plane is
//! what turns it into a direction: the normal is the sweep direction, and the x axis
//! says which way the profile's own x points once it is in space.

use crate::geometry::{Point2, Point3, Vector3};
use serde::{Deserialize, Serialize};

/// A plane in space: an origin, a normal, and the direction its x axis takes.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub origin: Point3,
    /// Unit normal: the direction a profile on this plane is swept along.
    pub normal: Vector3,
    /// A direction in the plane, made perpendicular to the normal if it is not.
    pub x_axis: Vector3,
}

impl Plane {
    /// The plane a document's profiles are drawn on unless something says otherwise.
    pub fn xy() -> Self {
        Self {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
            x_axis: Vector3::new(1.0, 0.0, 0.0),
        }
    }

    /// A plane from an origin, a normal and a preferred x direction.
    ///
    /// The x axis is projected into the plane, so a caller may pass any direction that
    /// is not parallel to the normal; if it is parallel, the axis is chosen from the
    /// normal instead rather than failing, because the sweep does not depend on it.
    pub fn new(origin: Point3, normal: Vector3, x_axis: Vector3) -> Self {
        let normal = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        let x = x_axis - normal * x_axis.dot(normal);
        let x_axis = x.normalized().unwrap_or_else(|| {
            let helper = if normal.x.abs() < 0.9 {
                Vector3::new(1.0, 0.0, 0.0)
            } else {
                Vector3::new(0.0, 1.0, 0.0)
            };
            let u = normal.cross(helper);
            u.normalized().unwrap_or(helper)
        });
        Self {
            origin,
            normal,
            x_axis,
        }
    }

    /// The in-plane y axis, which completes a right-handed frame with the normal.
    pub fn y_axis(&self) -> Vector3 {
        self.normal.cross(self.x_axis)
    }

    /// A point in the plane's own coordinates, and a distance along its normal.
    pub fn point_at(&self, x: f64, y: f64, offset: f64) -> Point3 {
        let u = self.x_axis;
        let v = self.y_axis();
        let n = self.normal;
        Point3::new(
            self.origin.x + u.x * x + v.x * y + n.x * offset,
            self.origin.y + u.y * x + v.y * y + n.y * offset,
            self.origin.z + u.z * x + v.z * y + n.z * offset,
        )
    }

    /// A point in space as a point in the plane's own coordinates.
    ///
    /// The inverse of `point_at` at a zero offset: the plane's frame is orthonormal, so
    /// the components are dot products with its axes.
    pub fn to_2d(&self, point: Point3) -> Point2 {
        let d = Vector3::new(
            point.x - self.origin.x,
            point.y - self.origin.y,
            point.z - self.origin.z,
        );
        let v = self.y_axis();
        Point2::new(d.dot(self.x_axis), d.dot(v))
    }

    /// How far a point stands along the normal from the plane.
    pub fn offset_of(&self, point: Point3) -> f64 {
        let d = Vector3::new(
            point.x - self.origin.x,
            point.y - self.origin.y,
            point.z - self.origin.z,
        );
        d.dot(self.normal)
    }

    /// A direction in the plane's own coordinates as a direction in space.
    pub fn direction_at(&self, x: f64, y: f64) -> Vector3 {
        self.x_axis * x + self.y_axis() * y
    }

    /// Whether the frame is the identity one, which the fast paths may assume.
    pub fn is_xy(&self) -> bool {
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-12;
        close(self.normal.x, 0.0)
            && close(self.normal.y, 0.0)
            && close(self.normal.z, 1.0)
            && close(self.x_axis.x, 1.0)
            && close(self.x_axis.y, 0.0)
            && close(self.x_axis.z, 0.0)
            && close(self.origin.x, 0.0)
            && close(self.origin.y, 0.0)
            && close(self.origin.z, 0.0)
    }
}
