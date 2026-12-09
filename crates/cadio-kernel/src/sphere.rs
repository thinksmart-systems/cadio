//! A patch of a sphere: what it is worth in area, and what it contributes to a body's volume.
//!
//! A patch bounded by great-circle arcs is exact, not sampled: Girard's theorem gives its area
//! from the polygon's own interior angles, and the divergence theorem gives its share of the
//! volume from the same three or four corners. That is what a rounded corner of a body is — a
//! spherical patch meeting flat walls tangentially — so these two functions are the whole of
//! its geometry, and no tessellation is involved.
//!
//! A patch bounded by a **small** circle is a cap, and it is *not* a geodesic polygon: Girard measures the polygon
//! through the corners instead. Corner points cannot tell the two apart — three points of a great circle and three
//! of a small one look alike — but the boundary's **curves** can, and only a body knows them, so the cap's closed
//! form lives in `mass::cap_face_area`.

use cadio_model::{Point3, Vector3};

/// The unit vector from `centre` to `point`, or `None` when the point is at the centre.
fn direction(centre: Point3, point: Point3) -> Option<Vector3> {
    (point - centre).normalized()
}

/// The area of the spherical polygon `corners`, in order, on a sphere of `radius`.
///
/// The interior angle at a corner is the angle between the directions of the two arcs leaving
/// it, measured in the tangent plane there; the area is the radius squared times how much the
/// angles exceed a flat polygon's, which is Girard's theorem for any number of sides.
///
/// `None` when a corner is the centre, when fewer than three corners are given, or when the
/// arcs do not close.
pub fn patch_area(centre: Point3, radius: f64, corners: &[Point3]) -> Option<f64> {
    let turns = turns(centre, corners)?;
    let mut excess = -((corners.len() as f64) - 2.0) * std::f64::consts::PI;
    for angle in &turns {
        excess += angle;
    }
    Some(radius * radius * excess)
}

/// `∫ u dA` over the patch: the outward unit normal integrated over its area, which is the
/// patch's *vector area*. For a patch on a sphere it is `radius²` times the same integral over
/// the unit sphere, and that has a closed form from the boundary arcs alone.
pub fn patch_normal_integral(centre: Point3, radius: f64, corners: &[Point3]) -> Option<Vector3> {
    let units = corners
        .iter()
        .map(|point| direction(centre, *point))
        .collect::<Option<Vec<Vector3>>>()?;
    if units.len() < 3 {
        return None;
    }
    let mut sum = Vector3::new(0.0, 0.0, 0.0);
    for index in 0..units.len() {
        let from = units[index];
        let to = units[(index + 1) % units.len()];
        let cross = Vector3::new(
            from.y * to.z - from.z * to.y,
            from.z * to.x - from.x * to.z,
            from.x * to.y - from.y * to.x,
        );
        // The wedge between two radii subtends the arc; a straight edge would give the cross
        // product, a great-circle arc gives it weighted by arc/sin(arc), which tends to one as
        // the arc shrinks.
        let arc = from.dot(to).clamp(-1.0, 1.0).acos();
        let weight = if arc.abs() < 1e-12 {
            1.0
        } else {
            arc / arc.sin()
        };
        sum = sum + cross * weight;
    }
    Some(sum * (0.5 * radius * radius))
}

/// The patch's share of a body's volume: `(1/3) ∫ x·n dA` over it.
///
/// With `x = centre + radius·u` and `n = u`, the integrand is `centre·u + radius`, so the term
/// is `(centre·∫u dA + radius·area) / 3` — the first part is what moves when the sphere is not
/// at the origin, and the second is the whole term when it is.
pub fn patch_volume_term(centre: Point3, radius: f64, corners: &[Point3]) -> Option<f64> {
    let area = patch_area(centre, radius, corners)?;
    let integral = patch_normal_integral(centre, radius, corners)?;
    let origin = Vector3::new(centre.x, centre.y, centre.z);
    Some((origin.dot(integral) + radius * area) / 3.0)
}

/// The interior angle at each corner, in the order the corners were given.
fn turns(centre: Point3, corners: &[Point3]) -> Option<Vec<f64>> {
    if corners.len() < 3 {
        return None;
    }
    let units = corners
        .iter()
        .map(|point| direction(centre, *point))
        .collect::<Option<Vec<Vector3>>>()?;
    let mut angles = Vec::with_capacity(units.len());
    for index in 0..units.len() {
        let here = units[index];
        let previous = units[(index + units.len() - 1) % units.len()];
        let next = units[(index + 1) % units.len()];
        // A corner's two arcs, as directions in the tangent plane at the corner.
        let from = previous - here * previous.dot(here);
        let to = next - here * next.dot(here);
        let (Some(from), Some(to)) = (from.normalized(), to.normalized()) else {
            return None;
        };
        angles.push(from.dot(to).clamp(-1.0, 1.0).acos());
    }
    Some(angles)
}
