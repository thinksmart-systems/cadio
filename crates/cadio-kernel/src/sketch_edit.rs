//! Closing a sketch outline: extending an end to a neighbour, and rounding or bevelling a corner.
//!
//! Three edits a person makes to an open or half-closed outline, all of them on straight segments of
//! one plane. Each answers the same question-first way: the geometry is computed here, exactly, and
//! the refusal names the condition that made the edit impossible, so the caller never has to invent
//! a sentence for "those two segments do not meet".
//!
//! The corner edits return the *points* they place rather than a re-written loop: a caller that owns
//! the arc indices of a contour is the one that knows how to insert them.

use cadio_model::Point2;

/// The smallest distance an edit may move or leave behind, in document units.
const EPSILON: f64 = 1e-7;

/// Why a sketch edit could not be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SketchEditError {
    /// A coordinate or a distance that is not a finite number.
    NotFinite,
    /// A distance that is not a positive number.
    Distance,
    /// A segment whose two ends coincide, so it has no direction.
    DegenerateSegment,
    /// Two segments whose directions do not cross: parallel or collinear.
    Parallel,
    /// No intersection lies ahead of the end being extended.
    NoIntersection,
    /// The radius or the bevel does not fit inside the two segments.
    DoesNotFit,
}

impl SketchEditError {
    /// The sentence a person reads.
    pub fn words(self) -> &'static str {
        match self {
            SketchEditError::NotFinite => "the coordinates must be finite numbers",
            SketchEditError::Distance => "the distance must be a positive number",
            SketchEditError::DegenerateSegment => "a segment of zero length has no direction",
            SketchEditError::Parallel => "the two segments are parallel or collinear",
            SketchEditError::NoIntersection => {
                "no other sketch segment lies ahead of the end being extended"
            }
            SketchEditError::DoesNotFit => {
                "the radius or bevel distance does not fit inside the two segments"
            }
        }
    }
}

fn finite(point: Point2) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

fn clean(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

fn clean_point(point: Point2) -> Point2 {
    Point2::new(clean(point.x), clean(point.y))
}

/// Whether two points are the same point, at sketch tolerance.
pub fn same_point(a: Point2, b: Point2) -> bool {
    a.distance(b) <= EPSILON
}

/// The unit direction from `from` to `to`.
fn direction(from: Point2, to: Point2) -> Result<(f64, f64), SketchEditError> {
    if !finite(from) || !finite(to) {
        return Err(SketchEditError::NotFinite);
    }
    let length = from.distance(to);
    if length <= EPSILON {
        return Err(SketchEditError::DegenerateSegment);
    }
    Ok(((to.x - from.x) / length, (to.y - from.y) / length))
}

/// The point `distance` along the first of two infinite lines, from `a0` along `da`.
///
/// `None` when the lines are parallel.
fn line_meeting(
    a0: Point2,
    da: (f64, f64),
    b0: Point2,
    db: (f64, f64),
) -> Option<(Point2, f64, f64)> {
    let denominator = da.0 * db.1 - da.1 * db.0;
    let scale = a0.distance(b0).max(1.0);
    if denominator.abs() <= EPSILON * scale {
        return None;
    }
    let dx = b0.x - a0.x;
    let dy = b0.y - a0.y;
    let t = (dx * db.1 - dy * db.0) / denominator;
    let s = (dx * da.1 - dy * da.0) / denominator;
    Some((Point2::new(a0.x + da.0 * t, a0.y + da.1 * t), t, s))
}

/// Extend the `start` or `end` of the segment `(from, to)` along its own line to the first point
/// where it meets one of `others`, and return the moved end and the meeting point.
///
/// The end is the one the caller names; the segment keeps its other end. An intersection that lies
/// behind the end being extended is not ahead of it, and only the nearest one ahead counts.
pub fn extend_to_first_intersection(
    from: Point2,
    to: Point2,
    extend_end: bool,
    others: &[(Point2, Point2)],
) -> Result<(Point2, Point2), SketchEditError> {
    let (anchor, moving) = if extend_end { (from, to) } else { (to, from) };
    let along = direction(anchor, moving)?;
    // Extending means looking past the moving end, so the search runs in the same direction.
    let mut best: Option<(f64, Point2)> = None;
    for &(a, b) in others {
        if !finite(a) || !finite(b) {
            continue;
        }
        let Ok(other) = direction(a, b) else {
            continue;
        };
        let Some((meeting, t, s)) = line_meeting(moving, along, a, other) else {
            continue;
        };
        // `t` runs from the moving end away from the segment; `s` must be on the other segment,
        // and both are distances because both directions are unit vectors.
        if t <= EPSILON || s < -EPSILON || s > a.distance(b) + EPSILON {
            continue;
        }
        if best.is_none_or(|(best, _)| t < best) {
            best = Some((t, meeting));
        }
    }
    let Some((t, meeting)) = best else {
        return Err(SketchEditError::NoIntersection);
    };
    let moved = Point2::new(moving.x + along.0 * t, moving.y + along.1 * t);
    Ok((clean_point(moved), clean_point(meeting)))
}

/// A corner rounded by an arc, or cut by a bevel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CornerTrim {
    /// The corner the two segments meet at.
    pub corner: Point2,
    /// Where the first segment now ends.
    pub first: Point2,
    /// Where the second segment now begins.
    pub second: Point2,
    /// How far from the corner the first segment was cut.
    pub first_distance: f64,
    /// How far from the corner the second segment was cut.
    pub second_distance: f64,
    /// The arc's centre, for a fillet; `None` for a chamfer.
    pub centre: Option<Point2>,
    /// The arc's radius, for a fillet; `None` for a chamfer.
    pub radius: Option<f64>,
}

impl CornerTrim {
    /// The arc the fillet places, as a start, a point it passes through and an end.
    pub fn fillet_through(&self) -> Option<(Point2, Point2, Point2)> {
        let centre = self.centre?;
        let radius = self.radius?;
        let mid_angle = {
            let a0 = (self.first.y - centre.y).atan2(self.first.x - centre.x);
            let a1 = (self.second.y - centre.y).atan2(self.second.x - centre.x);
            let mut sweep = a1 - a0;
            while sweep > std::f64::consts::PI {
                sweep -= std::f64::consts::TAU;
            }
            while sweep < -std::f64::consts::PI {
                sweep += std::f64::consts::TAU;
            }
            a0 + sweep * 0.5
        };
        Some((
            self.first,
            Point2::new(
                clean(centre.x + radius * mid_angle.cos()),
                clean(centre.y + radius * mid_angle.sin()),
            ),
            self.second,
        ))
    }
}

/// The two directions leaving a corner, and the half-angle between them.
#[allow(clippy::type_complexity)]
fn corner_geometry(
    corner: Point2,
    first: Point2,
    second: Point2,
) -> Result<((f64, f64), (f64, f64), f64), SketchEditError> {
    if !finite(corner) || !finite(first) || !finite(second) {
        return Err(SketchEditError::NotFinite);
    }
    let first_length = corner.distance(first);
    let second_length = corner.distance(second);
    if first_length <= EPSILON || second_length <= EPSILON {
        return Err(SketchEditError::DegenerateSegment);
    }
    let da = direction(corner, first)?;
    let db = direction(corner, second)?;
    let cosine = (da.0 * db.0 + da.1 * db.1).clamp(-1.0, 1.0);
    // Both directions point away from the corner, so a straight run leaves a half turn between them
    // (`cosine = -1`) and a doubled-back pair leaves none (`cosine = 1`); neither has a corner.
    if cosine.abs() > 0.999_999 {
        return Err(SketchEditError::Parallel);
    }
    let half = (cosine.acos()) * 0.5;
    let tan = half.tan();
    if !tan.is_finite() || tan <= EPSILON {
        return Err(SketchEditError::DoesNotFit);
    }
    Ok((da, db, tan))
}

/// Round the corner where two segments meet with an arc of `radius`, cutting both back to where the
/// arc touches them.
///
/// The two segments are named by the point they meet at and their far ends, so the caller does not
/// have to say whether the corner is the start or the end of either one.
pub fn fillet_corner(
    corner: Point2,
    first: Point2,
    second: Point2,
    radius: f64,
) -> Result<CornerTrim, SketchEditError> {
    if !radius.is_finite() {
        return Err(SketchEditError::NotFinite);
    }
    if radius <= EPSILON {
        return Err(SketchEditError::Distance);
    }
    let (da, db, tan) = corner_geometry(corner, first, second)?;
    // The tangent length: both segments are cut this far from the corner.
    let back = radius / tan;
    let first_length = corner.distance(first);
    let second_length = corner.distance(second);
    if back >= first_length - EPSILON || back >= second_length - EPSILON {
        return Err(SketchEditError::DoesNotFit);
    }
    let tangent_first = Point2::new(corner.x + da.0 * back, corner.y + da.1 * back);
    let tangent_second = Point2::new(corner.x + db.0 * back, corner.y + db.1 * back);
    // The centre sits on the bisector, at the hypotenuse of the tangent triangle.
    let bisector = (da.0 + db.0, da.1 + db.1);
    let length = (bisector.0 * bisector.0 + bisector.1 * bisector.1).sqrt();
    if !length.is_finite() || length <= EPSILON {
        return Err(SketchEditError::Parallel);
    }
    let centre_distance = (back * back + radius * radius).sqrt();
    let centre = Point2::new(
        corner.x + bisector.0 / length * centre_distance,
        corner.y + bisector.1 / length * centre_distance,
    );
    if !finite(centre) || (centre.distance(tangent_first) - radius).abs() > 1e-6 * radius.max(1.0) {
        return Err(SketchEditError::DoesNotFit);
    }
    Ok(CornerTrim {
        corner: clean_point(corner),
        first: clean_point(tangent_first),
        second: clean_point(tangent_second),
        first_distance: clean(back),
        second_distance: clean(back),
        centre: Some(clean_point(centre)),
        radius: Some(radius),
    })
}

/// Cut the corner where two segments meet with a bevel, `first_distance` along the first segment
/// and `second_distance` along the second.
pub fn chamfer_corner(
    corner: Point2,
    first: Point2,
    second: Point2,
    first_distance: f64,
    second_distance: f64,
) -> Result<CornerTrim, SketchEditError> {
    if !first_distance.is_finite() || !second_distance.is_finite() {
        return Err(SketchEditError::NotFinite);
    }
    if first_distance <= EPSILON || second_distance <= EPSILON {
        return Err(SketchEditError::Distance);
    }
    let (da, db, _) = corner_geometry(corner, first, second)?;
    let first_length = corner.distance(first);
    let second_length = corner.distance(second);
    if first_distance >= first_length - EPSILON || second_distance >= second_length - EPSILON {
        return Err(SketchEditError::DoesNotFit);
    }
    Ok(CornerTrim {
        corner: clean_point(corner),
        first: clean_point(Point2::new(
            corner.x + da.0 * first_distance,
            corner.y + da.1 * first_distance,
        )),
        second: clean_point(Point2::new(
            corner.x + db.0 * second_distance,
            corner.y + db.1 * second_distance,
        )),
        first_distance: clean(first_distance),
        second_distance: clean(second_distance),
        centre: None,
        radius: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_meets_the_nearest_segment_ahead() {
        let from = Point2::new(0.0, 0.0);
        let to = Point2::new(2.0, 0.0);
        let others = [
            // A crossing further along, and a nearer one ahead of the end.
            (Point2::new(6.0, -1.0), Point2::new(6.0, 1.0)),
            (Point2::new(5.0, -1.0), Point2::new(5.0, 1.0)),
        ];
        let (moved, meeting) = extend_to_first_intersection(from, to, true, &others).unwrap();
        assert!((moved.x - 5.0).abs() < 1e-9 && moved.y.abs() < 1e-9);
        assert!(same_point(moved, meeting));
    }

    #[test]
    fn extension_behind_the_end_is_not_ahead_of_it() {
        let from = Point2::new(0.0, 0.0);
        let to = Point2::new(2.0, 0.0);
        let others = [(Point2::new(1.0, -1.0), Point2::new(1.0, 1.0))];
        assert_eq!(
            extend_to_first_intersection(from, to, true, &others),
            Err(SketchEditError::NoIntersection)
        );
    }

    #[test]
    fn extension_start_moves_the_other_end() {
        let from = Point2::new(0.0, 0.0);
        let to = Point2::new(2.0, 0.0);
        let others = [(Point2::new(-3.0, -1.0), Point2::new(-3.0, 1.0))];
        let (moved, _) = extend_to_first_intersection(from, to, false, &others).unwrap();
        assert!((moved.x + 3.0).abs() < 1e-9 && moved.y.abs() < 1e-9);
    }

    #[test]
    fn parallel_neighbours_never_meet() {
        let from = Point2::new(0.0, 0.0);
        let to = Point2::new(2.0, 0.0);
        let others = [(Point2::new(0.0, 1.0), Point2::new(2.0, 1.0))];
        assert_eq!(
            extend_to_first_intersection(from, to, true, &others),
            Err(SketchEditError::NoIntersection)
        );
    }

    #[test]
    fn a_right_angle_fillet_touches_both_legs() {
        let corner = Point2::new(0.0, 0.0);
        let trim =
            fillet_corner(corner, Point2::new(10.0, 0.0), Point2::new(0.0, 10.0), 2.0).unwrap();
        assert!((trim.first.x - 2.0).abs() < 1e-9 && trim.first.y.abs() < 1e-9);
        assert!((trim.second.y - 2.0).abs() < 1e-9 && trim.second.x.abs() < 1e-9);
        let centre = trim.centre.unwrap();
        assert!((centre.x - 2.0).abs() < 1e-9 && (centre.y - 2.0).abs() < 1e-9);
        let (from, through, to) = trim.fillet_through().unwrap();
        assert!(same_point(from, trim.first) && same_point(to, trim.second));
        let radius = trim.radius.unwrap();
        for point in [from, through, to] {
            assert!((centre.distance(point) - radius).abs() < 1e-9);
        }
    }

    #[test]
    fn a_fillet_too_large_for_its_legs_is_refused() {
        let corner = Point2::new(0.0, 0.0);
        assert_eq!(
            fillet_corner(corner, Point2::new(10.0, 0.0), Point2::new(0.0, 1.0), 5.0),
            Err(SketchEditError::DoesNotFit)
        );
    }

    #[test]
    fn a_zero_radius_and_a_straight_run_are_refused() {
        let corner = Point2::new(0.0, 0.0);
        let first = Point2::new(10.0, 0.0);
        assert_eq!(
            fillet_corner(corner, first, Point2::new(0.0, 10.0), 0.0),
            Err(SketchEditError::Distance)
        );
        assert_eq!(
            fillet_corner(corner, first, Point2::new(5.0, 0.0), 1.0),
            Err(SketchEditError::Parallel)
        );
    }

    #[test]
    fn an_equal_chamfer_cuts_both_legs_the_same() {
        let corner = Point2::new(0.0, 0.0);
        let trim = chamfer_corner(
            corner,
            Point2::new(10.0, 0.0),
            Point2::new(0.0, 10.0),
            3.0,
            3.0,
        )
        .unwrap();
        assert!(same_point(trim.first, Point2::new(3.0, 0.0)));
        assert!(same_point(trim.second, Point2::new(0.0, 3.0)));
        assert!(trim.centre.is_none());
    }

    #[test]
    fn an_unequal_chamfer_takes_each_distance_on_its_own_leg() {
        let corner = Point2::new(0.0, 0.0);
        let trim = chamfer_corner(
            corner,
            Point2::new(-10.0, 0.0),
            Point2::new(0.0, 10.0),
            4.0,
            1.5,
        )
        .unwrap();
        assert!(same_point(trim.first, Point2::new(-4.0, 0.0)));
        assert!(same_point(trim.second, Point2::new(0.0, 1.5)));
    }

    #[test]
    fn a_straight_collinear_run_is_refused_by_both_corner_edits() {
        // Three points on one line: the two directions leave the corner a half turn apart, which is
        // not a corner either edit can cut.
        let corner = Point2::new(0.0, 0.0);
        let back = Point2::new(-10.0, 0.0);
        let on = Point2::new(10.0, 0.0);
        assert_eq!(
            fillet_corner(corner, back, on, 1.0),
            Err(SketchEditError::Parallel)
        );
        assert_eq!(
            chamfer_corner(corner, back, on, 1.0, 1.0),
            Err(SketchEditError::Parallel)
        );
    }

    #[test]
    fn a_chamfer_past_the_end_of_a_leg_is_refused() {
        let corner = Point2::new(0.0, 0.0);
        assert_eq!(
            chamfer_corner(
                corner,
                Point2::new(2.0, 0.0),
                Point2::new(0.0, 10.0),
                3.0,
                1.0
            ),
            Err(SketchEditError::DoesNotFit)
        );
    }
}
