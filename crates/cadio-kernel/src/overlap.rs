//! What two surfaces are to each other.
//!
//! Every answer here is decided from the surfaces' own closed forms and the stated tolerance: an
//! answer says the two surfaces are the same one, cross each other, miss each other, or touch at a
//! point or along a line or circle. A pair that is not classified — a free-form surface, or a mixed analytic
//! pair with no closed form derived here — answers `None` rather than a guess, because a coincident
//! edge built on a guessed relation is a body that fails where it joins.
//!
//! The relations are symmetric: `classify_surfaces(a, b, tolerance)` and
//! `classify_surfaces(b, a, tolerance)` are the same answer, including the normal a tangency names.

use cadio_model::{Point3, SurfaceDef, Tolerance, Vector3};

/// How two surfaces stand to each other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SurfaceRelation {
    /// They share no point.
    Disjoint,
    /// They meet, and not tangentially: a line for two planes, a curve for a quadric and a plane.
    Transverse,
    /// They are the same surface, with normals pointing the same way or opposite ways.
    Coincident { same_sense: bool },
    /// They touch at one point without crossing, sharing a normal there.
    TangentPoint { point: Point3, normal: Vector3 },
    /// They touch along one straight line without crossing, sharing a normal along it.
    TangentLine { origin: Point3, direction: Vector3 },
    /// Rotating a tangent contact of the meridians gives one circle.
    TangentCircle {
        centre: Point3,
        axis: Vector3,
        radius: f64,
    },
}

/// The relation two surfaces have, when this classifier knows it.
///
/// `tolerance.linear()` bounds how far a point, offset or radius may stand from the exact relation
/// before it counts as a different one; `tolerance.angular()` bounds how far two directions may be
/// from parallel. Anything that is not a closed-form pair — a spline, a swept surface, or a mixed
/// analytic pair such as a plane and a cone — is `None`.
pub fn classify_surfaces(
    a: &SurfaceDef,
    b: &SurfaceDef,
    tolerance: Tolerance,
) -> Option<SurfaceRelation> {
    if !tolerance.linear().is_finite()
        || tolerance.linear() <= 0.0
        || !tolerance.angular().is_finite()
        || tolerance.angular() <= 0.0
    {
        return None;
    }
    match (a, b) {
        (SurfaceDef::Plane { .. }, SurfaceDef::Plane { .. }) => plane_plane(a, b, tolerance),
        (SurfaceDef::Plane { .. }, SurfaceDef::Cylinder { .. })
        | (SurfaceDef::Cylinder { .. }, SurfaceDef::Plane { .. }) => {
            plane_cylinder(a, b, tolerance)
        }
        (SurfaceDef::Plane { .. }, SurfaceDef::Sphere { .. })
        | (SurfaceDef::Sphere { .. }, SurfaceDef::Plane { .. }) => plane_sphere(a, b, tolerance),
        (SurfaceDef::Cylinder { .. }, SurfaceDef::Cylinder { .. }) => {
            cylinder_cylinder(a, b, tolerance)
        }
        (SurfaceDef::Sphere { .. }, SurfaceDef::Sphere { .. }) => sphere_sphere(a, b, tolerance),
        (SurfaceDef::Cone { .. }, SurfaceDef::Cone { .. }) => cone_cone(a, b, tolerance),
        (SurfaceDef::Plane { .. }, SurfaceDef::Torus { .. })
        | (SurfaceDef::Torus { .. }, SurfaceDef::Plane { .. }) => plane_torus(a, b, tolerance),
        (SurfaceDef::Cylinder { .. }, SurfaceDef::Torus { .. })
        | (SurfaceDef::Torus { .. }, SurfaceDef::Cylinder { .. }) => {
            let (centre, axis, major, minor) = torus(a).or_else(|| torus(b))?;
            let (origin, direction, radius) = cylinder(a).or_else(|| cylinder(b))?;
            let tilt = axis.cross(direction).length();
            let drift = (centre - origin).cross(direction).length() + (major + minor) * tilt;
            if tilt > tolerance.angular() || drift > tolerance.linear() {
                return None;
            }
            // Distance from the tube's centre to the straight meridian.
            let gap = (radius - major).abs() - minor;
            if gap > tolerance.linear() + drift {
                Some(SurfaceRelation::Disjoint)
            } else if gap.abs() + drift <= tolerance.linear() {
                Some(SurfaceRelation::TangentCircle {
                    centre,
                    axis,
                    radius,
                })
            } else if gap < -tolerance.linear() - drift {
                Some(SurfaceRelation::Transverse)
            } else {
                None
            }
        }
        (SurfaceDef::Torus { .. }, SurfaceDef::Torus { .. }) => torus_torus(a, b, tolerance),
        _ => None,
    }
}

fn plane(surface: &SurfaceDef) -> Option<(Point3, Vector3)> {
    match surface {
        SurfaceDef::Plane { origin, normal } => Some((*origin, normal.normalized()?)),
        _ => None,
    }
}

fn cylinder(surface: &SurfaceDef) -> Option<(Point3, Vector3, f64)> {
    match surface {
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => Some((*origin, axis.normalized()?, *radius)),
        _ => None,
    }
}

fn sphere(surface: &SurfaceDef) -> Option<(Point3, f64)> {
    match surface {
        SurfaceDef::Sphere { centre, radius } => Some((*centre, *radius)),
        _ => None,
    }
}

fn cone(surface: &SurfaceDef) -> Option<(Point3, Vector3, f64)> {
    match surface {
        SurfaceDef::Cone { apex, axis, slope } => Some((*apex, axis.normalized()?, *slope)),
        _ => None,
    }
}

/// A torus's centre, unit axis and two radii, when it is one this classifier can read: a **ring**
/// torus, `R > |r| > 0`, whose frame normal is the outward one all the way round.
fn torus(surface: &SurfaceDef) -> Option<(Point3, Vector3, f64, f64)> {
    let SurfaceDef::Torus {
        centre,
        axis,
        major_radius,
        minor_radius,
    } = surface
    else {
        return None;
    };
    if !major_radius.is_finite()
        || !minor_radius.is_finite()
        || *minor_radius <= 0.0
        || *major_radius <= *minor_radius
    {
        return None;
    }
    Some((*centre, axis.normalized()?, *major_radius, *minor_radius))
}

/// A plane and a torus, decided from the torus's own extent along the plane's normal.
///
/// A torus point stands `R·m + r·cos v·m + r·sin v·a` from its centre along a unit normal, where `m`
/// is the radial's share of that normal and `a` the axis's; maximising over the ring and the tube
/// gives `R·√(1 − a²) + r`. For a normal parallel to the axis, the extreme points
/// form a circle. Leave oblique sections within reach to the marcher.
fn plane_torus(a: &SurfaceDef, b: &SurfaceDef, tolerance: Tolerance) -> Option<SurfaceRelation> {
    let (origin_plane, normal) = plane(a).or_else(|| plane(b))?;
    let (centre, axis, major, minor) = torus(a).or_else(|| torus(b))?;
    let tilt = axis.cross(normal).length();
    let reach = major * tilt + minor;
    let distance = (centre - origin_plane).dot(normal).abs();
    if distance > reach + tolerance.linear() {
        return Some(SurfaceRelation::Disjoint);
    }
    if tilt <= tolerance.angular() && (distance - minor).abs() + major * tilt <= tolerance.linear()
    {
        return Some(SurfaceRelation::TangentCircle {
            centre: centre
                + axis * minor.copysign((origin_plane - centre).dot(normal) * normal.dot(axis)),
            axis,
            radius: major,
        });
    }
    None
}

/// Coaxial rings reduce to two circles in the same meridian plane.
fn torus_torus(a: &SurfaceDef, b: &SurfaceDef, tolerance: Tolerance) -> Option<SurfaceRelation> {
    let (centre_a, axis_a, major_a, minor_a) = torus(a)?;
    let (centre_b, axis_b, major_b, minor_b) = torus(b)?;
    let offset = centre_b - centre_a;
    let tilt = axis_a.cross(axis_b).length();
    // The meridian reduction must hold around the entire ring, in either order.
    let eccentricity = offset
        .cross(axis_a)
        .length()
        .max(offset.cross(axis_b).length());
    let drift = eccentricity + tilt * (major_a + minor_a).max(major_b + minor_b);
    if tilt <= tolerance.angular() && drift <= tolerance.linear() {
        let height = offset.dot(axis_a);
        let radial = major_b - major_a;
        let distance = radial.hypot(height);
        let outer = minor_a + minor_b;
        let inner = (minor_a - minor_b).abs();
        if distance + inner + drift <= tolerance.linear() {
            return Some(SurfaceRelation::Coincident { same_sense: true });
        }
        if distance > outer + tolerance.linear() + drift
            || distance < inner - tolerance.linear() - drift
        {
            return Some(SurfaceRelation::Disjoint);
        }
        // For internal contact the smaller circle's centre is between the
        // larger one's centre and the contact, regardless of operand order.
        if distance <= tolerance.linear() {
            return None;
        }
        let reach = if (distance - outer).abs() + drift <= tolerance.linear() {
            minor_a
        } else if (distance - inner).abs() + drift <= tolerance.linear() {
            minor_a.copysign(minor_a - minor_b)
        } else {
            return None;
        };
        let t = reach / distance;
        return Some(SurfaceRelation::TangentCircle {
            centre: centre_a + axis_a * (height * t),
            axis: canonical_direction(axis_a),
            radius: major_a + radial * t,
        });
    }

    // Rings off one axis: the balls they sit inside decide the misses, and the rest is the march's.
    let reach = major_a + minor_a + major_b + minor_b;
    if offset.length() > reach + tolerance.linear() {
        return Some(SurfaceRelation::Disjoint);
    }
    None
}

fn unit(vector: Vector3) -> Vector3 {
    vector.normalized().unwrap_or(Vector3::ZERO)
}

/// The same line read the same way whichever argument came first: a direction with its largest
/// component positive. A tangency line has no intrinsic sense, and a caller comparing two
/// classifications must not see a sign that only the argument order decided.
fn canonical_direction(direction: Vector3) -> Vector3 {
    let components = [direction.x, direction.y, direction.z];
    let mut largest = 0;
    for index in 1..3 {
        if components[index].abs() > components[largest].abs() {
            largest = index;
        }
    }
    if components[largest] < 0.0 {
        direction * -1.0
    } else {
        direction
    }
}

/// Two planes: parallel ones are the same plane or miss each other, and any other pair crosses in a
/// line that is unbounded on both.
fn plane_plane(a: &SurfaceDef, b: &SurfaceDef, tolerance: Tolerance) -> Option<SurfaceRelation> {
    let (origin_a, normal_a) = plane(a)?;
    let (origin_b, normal_b) = plane(b)?;
    if normal_a.cross(normal_b).length() > tolerance.angular() {
        return Some(SurfaceRelation::Transverse);
    }
    let offset = (origin_b - origin_a).dot(normal_a);
    if offset.abs() <= tolerance.linear() {
        Some(SurfaceRelation::Coincident {
            same_sense: normal_a.dot(normal_b) > 0.0,
        })
    } else {
        Some(SurfaceRelation::Disjoint)
    }
}

/// A plane and a cylinder: square to the axis it cuts a circle; parallel to the axis its distance
/// from the axis decides, and otherwise it cuts the tube everywhere.
fn plane_cylinder(a: &SurfaceDef, b: &SurfaceDef, tolerance: Tolerance) -> Option<SurfaceRelation> {
    // The pair reaches here in either order, so each surface is read where it is.
    let (origin_plane, normal) = plane(a).or_else(|| plane(b))?;
    let (origin_cylinder, axis, radius) = cylinder(a).or_else(|| cylinder(b))?;
    if !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    let alignment = normal.dot(axis).abs();
    if alignment >= 1.0 - tolerance.angular() {
        return Some(SurfaceRelation::Transverse);
    }
    if alignment <= tolerance.angular() {
        let signed = (origin_cylinder - origin_plane).dot(normal);
        let distance = signed.abs();
        if (distance - radius).abs() <= tolerance.linear() {
            // The touching generator is the one nearest the plane, and it lies in the plane.
            let origin = origin_cylinder + normal * -signed;
            return Some(SurfaceRelation::TangentLine {
                origin,
                direction: axis,
            });
        }
        return Some(if distance < radius {
            SurfaceRelation::Transverse
        } else {
            SurfaceRelation::Disjoint
        });
    }
    Some(SurfaceRelation::Transverse)
}

/// A plane and a sphere: the distance from the centre to the plane, against the radius.
fn plane_sphere(a: &SurfaceDef, b: &SurfaceDef, tolerance: Tolerance) -> Option<SurfaceRelation> {
    let (origin_plane, normal) = plane(a).or_else(|| plane(b))?;
    let (centre, radius) = sphere(a).or_else(|| sphere(b))?;
    if !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    let signed = (centre - origin_plane).dot(normal);
    let distance = signed.abs();
    if (distance - radius).abs() <= tolerance.linear() {
        let point = centre + normal * -signed;
        return Some(SurfaceRelation::TangentPoint {
            point,
            normal: unit(point - centre),
        });
    }
    Some(if distance < radius {
        SurfaceRelation::Transverse
    } else {
        SurfaceRelation::Disjoint
    })
}

/// The same point of a line stated the same way whichever argument came first: the point closest
/// to the world origin, so an offset along the line does not change it. A tangency line has no
/// intrinsic point, and a caller comparing two classifications must not see one only the argument
/// order chose.
fn canonical_point_on_line(point: Point3, direction: Vector3) -> Point3 {
    let offset = Vector3::from(point);
    let at = offset - direction * offset.dot(direction);
    Point3::new(at.x, at.y, at.z)
}

/// The closest pair of points, one on each of two lines. Two lines at an angle have exactly one
/// such pair.
fn closest_points_on_lines(
    origin_a: Point3,
    axis_a: Vector3,
    origin_b: Point3,
    axis_b: Vector3,
) -> (Point3, Point3) {
    let offset = origin_a - origin_b;
    let alignment = axis_a.dot(axis_b);
    let first = offset.dot(axis_a);
    let second = offset.dot(axis_b);
    let denominator = 1.0 - alignment * alignment;
    let along_b = (second - alignment * first) / denominator;
    let along_a = alignment * along_b - first;
    (origin_a + axis_a * along_a, origin_b + axis_b * along_b)
}

/// Two cylinders: parallel axes reduce to their radii about one line, and skew axes to how close
/// the two axis lines come.
fn cylinder_cylinder(
    a: &SurfaceDef,
    b: &SurfaceDef,
    tolerance: Tolerance,
) -> Option<SurfaceRelation> {
    let (origin_a, axis_a, radius_a) = cylinder(a)?;
    let (origin_b, axis_b, radius_b) = cylinder(b)?;
    if !radius_a.is_finite() || !radius_b.is_finite() || radius_a <= 0.0 || radius_b <= 0.0 {
        return None;
    }
    let offset = origin_b - origin_a;
    if axis_a.cross(axis_b).length() <= tolerance.angular() {
        let across = offset - axis_a * offset.dot(axis_a);
        let distance = across.length();
        if distance <= tolerance.linear() {
            return Some(if (radius_a - radius_b).abs() <= tolerance.linear() {
                // The evaluator's normal is outward whichever way the axis is stated, so two
                // coincident tubes always carry the same sense.
                SurfaceRelation::Coincident { same_sense: true }
            } else {
                SurfaceRelation::Disjoint
            });
        }
        let direction = canonical_direction(unit(axis_a));
        // External tangency: each tube touches the other from outside.
        if (distance - (radius_a + radius_b)).abs() <= tolerance.linear() {
            let origin =
                canonical_point_on_line(origin_a + across * (radius_a / distance), direction);
            return Some(SurfaceRelation::TangentLine { origin, direction });
        }
        // Internal tangency: the smaller tube touches the larger from inside.
        if (distance - (radius_a - radius_b).abs()).abs() <= tolerance.linear() {
            let sign = if radius_a >= radius_b { 1.0 } else { -1.0 };
            let origin = canonical_point_on_line(
                origin_a + across * (sign * radius_a / distance),
                direction,
            );
            return Some(SurfaceRelation::TangentLine { origin, direction });
        }
        return Some(
            if distance > radius_a + radius_b || distance < (radius_a - radius_b).abs() {
                SurfaceRelation::Disjoint
            } else {
                SurfaceRelation::Transverse
            },
        );
    }
    // Skew axes: how close the two lines come decides. A gap of exactly the two radii is a point
    // tangency, and anything further is a gap.
    let chord = axis_a.cross(axis_b);
    let gap = (offset.dot(chord) / chord.length()).abs();
    let reach = radius_a + radius_b;
    if (gap - reach).abs() <= tolerance.linear() {
        let (near_a, near_b) = closest_points_on_lines(origin_a, axis_a, origin_b, axis_b);
        let span = near_b - near_a;
        let contact = near_a + span * (radius_a / reach);
        return Some(SurfaceRelation::TangentPoint {
            point: contact,
            normal: canonical_direction(unit(span)),
        });
    }
    Some(if gap > reach + tolerance.linear() {
        SurfaceRelation::Disjoint
    } else {
        SurfaceRelation::Transverse
    })
}

/// Two spheres: the distance between centres, against the sum and the difference of the radii.
fn sphere_sphere(a: &SurfaceDef, b: &SurfaceDef, tolerance: Tolerance) -> Option<SurfaceRelation> {
    let (centre_a, radius_a) = sphere(a)?;
    let (centre_b, radius_b) = sphere(b)?;
    if !radius_a.is_finite() || !radius_b.is_finite() || radius_a <= 0.0 || radius_b <= 0.0 {
        return None;
    }
    let offset = centre_b - centre_a;
    let distance = offset.length();
    if distance <= tolerance.linear() {
        return Some(if (radius_a - radius_b).abs() <= tolerance.linear() {
            SurfaceRelation::Coincident { same_sense: true }
        } else {
            SurfaceRelation::Disjoint
        });
    }
    let direction = unit(offset);
    if (distance - (radius_a + radius_b)).abs() <= tolerance.linear() {
        return Some(SurfaceRelation::TangentPoint {
            point: centre_a + direction * radius_a,
            normal: canonical_direction(direction),
        });
    }
    let inner = (radius_a - radius_b).abs();
    if (distance - inner).abs() <= tolerance.linear() {
        let sign = if radius_a >= radius_b { 1.0 } else { -1.0 };
        return Some(SurfaceRelation::TangentPoint {
            point: centre_a + direction * (sign * radius_a),
            normal: canonical_direction(direction * sign),
        });
    }
    Some(if distance < inner || distance > radius_a + radius_b {
        SurfaceRelation::Disjoint
    } else {
        SurfaceRelation::Transverse
    })
}

/// Two cones: only coaxial pairs are decided, because a slope and an apex describe a surface no
/// other relation here can name.
///
/// Same apex and matching slope (or the same slope against an opposed axis) is the same surface.
/// Different apexes with the same slope are translates along the axis and never meet. Different
/// slopes on one axis cross on the circle where their axial positions agree.
fn cone_cone(a: &SurfaceDef, b: &SurfaceDef, tolerance: Tolerance) -> Option<SurfaceRelation> {
    let (apex_a, axis_a, slope_a) = cone(a)?;
    let (apex_b, axis_b, slope_b) = cone(b)?;
    if !slope_a.is_finite() || !slope_b.is_finite() || slope_a == 0.0 || slope_b == 0.0 {
        return None;
    }
    if axis_a.cross(axis_b).length() > tolerance.angular() {
        return None;
    }
    let same_direction = axis_a.dot(axis_b) > 0.0;
    // The second cone stated about the first one's axis, so its slope carries the sense with it.
    let slope_b = if same_direction { slope_b } else { -slope_b };
    let offset = apex_b - apex_a;
    let along = offset.dot(axis_a);
    let across = offset - axis_a * along;
    if across.length() > tolerance.linear() {
        return None;
    }
    let slope_scale = 1.0_f64.max(slope_a.abs()).max(slope_b.abs());
    let matching_slope = (slope_a - slope_b).abs() <= tolerance.angular() * slope_scale;
    if offset.length() <= tolerance.linear() {
        // A cone's normal is outward on both nappes, so coincident cones share their sense too.
        return matching_slope.then_some(SurfaceRelation::Coincident { same_sense: true });
    }
    if matching_slope {
        return Some(SurfaceRelation::Disjoint);
    }
    // The two axes agree at the axial position where both state the same radius.
    let axial = along * slope_b / (slope_b - slope_a);
    if (slope_a * axial).abs() <= tolerance.linear() {
        return None;
    }
    Some(SurfaceRelation::Transverse)
}
