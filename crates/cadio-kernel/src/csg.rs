//! Polygons, planes and a BSP tree: the pieces a body-to-body boolean is made of.
//!
//! This module knows nothing about `Body`; it decides which parts of a polygon are inside
//! another solid and which are outside, and hands the pieces back in order. Welding those
//! pieces into shells, edges and vertices is the next layer up, and keeping the two apart is
//! what lets the clipping be tested on its own.

use cadio_model::{CurveDef, Point2, Point3, Vector3};

use crate::spatial::{orient2d, orient3d};

/// A polygon wound so its normal points out of the material.
#[derive(Clone, Debug, PartialEq)]
pub struct Polygon {
    pub points: Vec<Point3>,
}

/// Which side of a plane a point is on, with a band for "on it".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Front,
    Back,
    On,
    Spanning,
}

/// A plane, in the form the clipping needs: a unit normal and an offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub normal: Vector3,
    pub offset: f64,
}

impl Plane {
    /// The plane a polygon lies in, from the polygon's own winding.
    ///
    /// Newell's sum rather than the first three points: at a reflex vertex the first three
    /// points turn the *wrong way*, and a plane built from them would report a concave
    /// polygon's piece as the empty side of a notch.
    pub fn of(polygon: &Polygon) -> Option<Self> {
        let count = polygon.points.len();
        if count < 3 {
            return None;
        }
        let mut sum = Vector3::new(0.0, 0.0, 0.0);
        for index in 0..count {
            let one = polygon.points[index];
            let two = polygon.points[(index + 1) % count];
            sum = sum + Vector3::from(one).cross(Vector3::from(two));
        }
        let normal = sum.normalized()?;
        Some(Plane {
            normal,
            offset: normal.dot(Vector3::from(polygon.points[0])),
        })
    }

    pub fn signed_distance(&self, point: Point3) -> f64 {
        self.normal.dot(Vector3::from(point)) - self.offset
    }

    pub fn side(&self, point: Point3, tolerance: f64) -> Side {
        let distance = self.signed_distance(point);
        if distance > tolerance {
            Side::Front
        } else if distance < -tolerance {
            Side::Back
        } else {
            Side::On
        }
    }

    pub fn flipped(&self) -> Self {
        Plane {
            normal: self.normal * -1.0,
            offset: -self.offset,
        }
    }

    /// The exact side of a point: in front, behind, or exactly on the plane.
    ///
    /// [`Plane::side`] answers with the tolerance band a CAD operation states, which is what
    /// classification asks of it; this answers the sign alone, exactly, which is what a split wants
    /// when a rounded distance would put a vertex on the wrong side of a crossing.
    pub fn exact_side(&self, point: Point3) -> f64 {
        let (u, v) = CurveDef::basis(self.normal);
        let along = self.normal * self.offset;
        let origin = Point3::new(along.x, along.y, along.z);
        // The frame's basis has `u x v = normal`, so the tetrahedron's signed volume is the signed
        // distance along the normal, and `orient3d` evaluates it without rounding a sign away.
        orient3d(point, origin + u, origin + v, origin)
    }
}

/// Split one polygon by a plane.
///
/// Returns the pieces in front, the pieces behind, and the coplanar piece when the polygon lies
/// in the plane. A **concave** polygon crosses a plane more than twice and falls into more than
/// one piece on a side, so each side is a list.
pub fn split(
    polygon: &Polygon,
    plane: &Plane,
    tolerance: f64,
) -> (Vec<Polygon>, Vec<Polygon>, Option<Polygon>) {
    let count = polygon.points.len();
    let mut kinds: Vec<Side> = Vec::with_capacity(count);
    for point in &polygon.points {
        kinds.push(plane.side(*point, tolerance));
    }
    let front_any = kinds.contains(&Side::Front);
    let back_any = kinds.contains(&Side::Back);
    match (front_any, back_any) {
        (false, false) => (Vec::new(), Vec::new(), Some(polygon.clone())),
        (true, false) => (vec![polygon.clone()], Vec::new(), None),
        (false, true) => (Vec::new(), vec![polygon.clone()], None),
        (true, true) => {
            let Some(reference) = Plane::of(polygon).map(|plane| plane.normal) else {
                return (vec![polygon.clone()], Vec::new(), None);
            };
            let mut crossing_on_edge: Vec<Option<usize>> = vec![None; count];
            let mut crossings: Vec<(usize, Point3)> = Vec::new();
            for edge in 0..count {
                let next = (edge + 1) % count;
                let (leaving, entering) = (kinds[edge], kinds[next]);
                if leaving == Side::On || entering == Side::On || leaving == entering {
                    continue;
                }
                if let Some(point) = crossing(polygon.points[edge], polygon.points[next], plane) {
                    crossing_on_edge[edge] = Some(crossings.len());
                    crossings.push((edge, point));
                }
            }
            let m = crossings.len();
            if m < 2 {
                return (vec![polygon.clone()], Vec::new(), None);
            }
            let Some(partner) = pair_crossings(polygon, reference, plane, &crossings) else {
                return (vec![polygon.clone()], Vec::new(), None);
            };
            let next_side = |index: usize| kinds[(crossings[index].0 + 1) % count];

            let mut front: Vec<Polygon> = Vec::new();
            let mut back: Vec<Polygon> = Vec::new();
            for side in [Side::Front, Side::Back] {
                let mut walked = vec![false; m];
                for start in 0..m {
                    if walked[start] || next_side(start) != side {
                        continue;
                    }
                    // Walk: boundary chain while on this side, then across the plane to the
                    // partner crossing, which starts the next chain on the same side.
                    let mut points: Vec<Point3> = vec![crossings[start].1];
                    let mut current = start;
                    let mut guard = 0;
                    loop {
                        walked[current] = true;
                        let mut edge = (crossings[current].0 + 1) % count;
                        let end;
                        loop {
                            guard += 1;
                            if guard > 4 * count {
                                return (vec![polygon.clone()], Vec::new(), None);
                            }
                            let kind = kinds[edge];
                            if kind == Side::On {
                                points.push(polygon.points[edge]);
                                edge = (edge + 1) % count;
                                continue;
                            }
                            if kind != side {
                                // The boundary left the side without a crossing: the polygon is
                                // not simple around this plane, so the whole thing is returned
                                // and the caller refuses.
                                return (vec![polygon.clone()], Vec::new(), None);
                            }
                            points.push(polygon.points[edge]);
                            if let Some(index) = crossing_on_edge[edge] {
                                end = index;
                                break;
                            }
                            edge = (edge + 1) % count;
                        }
                        points.push(crossings[end].1);
                        walked[end] = true;
                        let Some(other) = partner[end] else {
                            return (vec![polygon.clone()], Vec::new(), None);
                        };
                        if other == start {
                            break;
                        }
                        if next_side(other) != side {
                            return (vec![polygon.clone()], Vec::new(), None);
                        }
                        points.push(crossings[other].1);
                        current = other;
                    }
                    if points.len() < 3 {
                        return (vec![polygon.clone()], Vec::new(), None);
                    }
                    let piece = Polygon { points };
                    // A piece that turns against the polygon's own normal is the empty side of
                    // a notch, not material. The turn is read exactly, so a near-coplanar piece
                    // cannot be kept or dropped on a rounded sign.
                    let facing = orientation(&piece, reference);
                    if facing.is_nan() || facing <= 0.0 {
                        continue;
                    }
                    match side {
                        Side::Front => front.push(piece),
                        Side::Back => back.push(piece),
                        _ => {}
                    }
                }
            }
            (front, back, None)
        }
    }
}

/// Pair each crossing with the one it is joined to along the plane, where the segment between
/// the two lies inside the polygon.
fn pair_crossings(
    polygon: &Polygon,
    reference: Vector3,
    plane: &Plane,
    crossings: &[(usize, Point3)],
) -> Option<Vec<Option<usize>>> {
    let line = plane.normal.cross(reference).normalized()?;
    let mut order: Vec<usize> = (0..crossings.len()).collect();
    order.sort_by(|left, right| {
        let one = Vector3::from(crossings[*left].1).dot(line);
        let two = Vector3::from(crossings[*right].1).dot(line);
        one.total_cmp(&two)
    });
    let mut partner = vec![None; crossings.len()];
    for pair in order.chunks(2) {
        if pair.len() != 2 {
            return None;
        }
        let (one, two) = (crossings[pair[0]].1, crossings[pair[1]].1);
        let middle = Point3::new(
            (one.x + two.x) * 0.5,
            (one.y + two.y) * 0.5,
            (one.z + two.z) * 0.5,
        );
        if inside(polygon, reference, middle) {
            partner[pair[0]] = Some(pair[1]);
            partner[pair[1]] = Some(pair[0]);
        }
    }
    Some(partner)
}

/// Whether a point on a polygon's own plane lies inside it, exactly.
///
/// Whether an edge crosses the line through the point is decided by an exact orientation rather
/// than by an interpolated crossing: an edge that meets the line within rounding of the point is a
/// crossing no rounded x can resolve, and `orient2d` can.
pub fn inside(polygon: &Polygon, reference: Vector3, point: Point3) -> bool {
    if polygon.points.len() < 3 {
        return false;
    }
    let (u, v) = CurveDef::basis(reference);
    let project = |p: Point3| {
        let d = p - polygon.points[0];
        Point2::new(d.dot(u), d.dot(v))
    };
    let target = project(point);
    let mut inside = false;
    let count = polygon.points.len();
    for index in 0..count {
        let from = project(polygon.points[index]);
        let to = project(polygon.points[(index + 1) % count]);
        let side = orient2d(target, from, to);
        // A point on the rim is on the closed region, the rule this kernel uses everywhere.
        if side == 0.0 && between(target, from, to) {
            return true;
        }
        // The crossing lies to the right of the point exactly when the point and the edge's
        // direction put it there: `orient2d(p, from, to) / (to.y - from.y) = x_cross - p.x`.
        if (from.y > target.y) != (to.y > target.y) && (to.y > from.y) == (side > 0.0) {
            inside = !inside;
        }
    }
    inside
}

/// Whether `point`, known to be on the line through `from` and `to`, lies between them.
fn between(point: Point2, from: Point2, to: Point2) -> bool {
    point.x >= from.x.min(to.x)
        && point.x <= from.x.max(to.x)
        && point.y >= from.y.min(to.y)
        && point.y <= from.y.max(to.y)
}

/// The sign of a planar loop's winding around `reference`: positive when the loop winds the way the
/// reference normal points, negative the other way, and `0.0` when it encloses nothing.
///
/// The turn is read at the loop's lowest, then leftmost, corner, where the loop turns its own way.
/// A concave polygon's first three points can turn the other way, which is why the plane itself is
/// built from Newell's sum rather than from them.
pub fn orientation(polygon: &Polygon, reference: Vector3) -> f64 {
    let count = polygon.points.len();
    if count < 3 {
        return 0.0;
    }
    let (u, v) = CurveDef::basis(reference);
    let project = |p: Point3| {
        let d = p - polygon.points[0];
        Point2::new(d.dot(u), d.dot(v))
    };
    let mut lowest = 0;
    let mut corner = project(polygon.points[0]);
    for (index, point) in polygon.points.iter().enumerate().skip(1) {
        let projected = project(*point);
        if projected.y < corner.y || (projected.y == corner.y && projected.x < corner.x) {
            lowest = index;
            corner = projected;
        }
    }
    // A duplicate or coincident point next to the corner has no turn of its own; walk past it to
    // the first neighbour that stands somewhere else, so a valid face is not read as a zero turn.
    let mut previous = None;
    for distance in 1..count {
        let projected = project(polygon.points[(lowest + count - distance) % count]);
        if projected.x != corner.x || projected.y != corner.y {
            previous = Some(projected);
            break;
        }
    }
    let mut next = None;
    for distance in 1..count {
        let projected = project(polygon.points[(lowest + distance) % count]);
        if projected.x != corner.x || projected.y != corner.y {
            next = Some(projected);
            break;
        }
    }
    match (previous, next) {
        (Some(previous), Some(next)) => orient2d(previous, corner, next),
        _ => 0.0,
    }
}

/// Where the segment between two points, on opposite sides, meets the plane.
fn crossing(from: Point3, to: Point3, plane: &Plane) -> Option<Point3> {
    // Opposite signs are the crossing; the exact predicate decides them, so an edge that only
    // grazes the plane is not a crossing however small its rounded distances are.
    let from_side = plane.exact_side(from);
    let to_side = plane.exact_side(to);
    if !(from_side.is_finite() && to_side.is_finite())
        || from_side == 0.0
        || to_side == 0.0
        || (from_side > 0.0) == (to_side > 0.0)
    {
        return None;
    }
    let distance_from = plane.signed_distance(from);
    let distance_to = plane.signed_distance(to);
    let total = distance_from - distance_to;
    if total.abs() <= f64::MIN_POSITIVE {
        return None;
    }
    let t = distance_from / total;
    Some(Point3::new(
        from.x + (to.x - from.x) * t,
        from.y + (to.y - from.y) * t,
        from.z + (to.z - from.z) * t,
    ))
}
