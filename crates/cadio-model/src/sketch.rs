//! Sketch profiles: one closed loop of lines and arcs.
//!
//! A profile is a shape, not a parameter block: the region an operation is built
//! from, as a closed, oriented loop of segments in its own plane. `Rectangle` and
//! `Circle` are constructors that emit the segments they are made of, so the kernel
//! has one sweep to understand instead of one builder per shape. See
//! `docs/adr/0011-a-profile-is-a-closed-loop.md`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::geometry::{Point2, Point3};
use crate::nurbs::{NurbsCurve, NurbsError};

/// How an arc is traversed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    /// Counter-clockwise, the positive direction in the plane.
    Ccw,
    /// Clockwise.
    Cw,
}

impl Turn {
    /// The sign a sweep in this direction carries.
    pub fn sign(self) -> f64 {
        match self {
            Turn::Ccw => 1.0,
            Turn::Cw => -1.0,
        }
    }
}

/// The smallest sweep an arc may have, and the largest, in radians.
const FULL_TURN: f64 = std::f64::consts::TAU;
const HALF_TURN: f64 = std::f64::consts::PI;

/// One piece of a profile's boundary.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Segment {
    /// A straight segment from one point to another.
    Line { from: Point2, to: Point2 },
    /// A circular arc. The radius is carried and checked against both endpoints: a
    /// stated radius that disagrees with its own endpoints is a refusal.
    Arc {
        centre: Point2,
        radius: f64,
        from: Point2,
        to: Point2,
        turn: Turn,
    },
}

/// The signed sweep of an arc, from its endpoints and its direction.
fn arc_sweep(centre: Point2, from: Point2, to: Point2, turn: Turn) -> f64 {
    let a0 = (from.y - centre.y).atan2(from.x - centre.x);
    let a1 = (to.y - centre.y).atan2(to.x - centre.x);
    let mut sweep = a1 - a0;
    match turn {
        Turn::Ccw => {
            while sweep <= 0.0 {
                sweep += FULL_TURN;
            }
        }
        Turn::Cw => {
            while sweep >= 0.0 {
                sweep -= FULL_TURN;
            }
        }
    }
    sweep
}

impl Segment {
    /// An arc that starts at `from`, passes through `through` and ends at `to`.
    ///
    /// This is the form a person draws with: three clicks describe a bulge, and the centre
    /// and the turn are consequences rather than inputs. Three points on a line sit on no
    /// circle, so they are refused by name instead of being given an enormous radius; the
    /// loop check still decides whether the resulting sweep is one an outline can use.
    pub fn arc_through(from: Point2, through: Point2, to: Point2) -> Result<Segment, ProfileError> {
        // Twice the signed area of the triangle, which is also the denominator of the
        // circumcentre.
        let double_area = 2.0
            * (from.x * (through.y - to.y)
                + through.x * (to.y - from.y)
                + to.x * (from.y - through.y));
        let span = from
            .distance(to)
            .max(from.distance(through))
            .max(through.distance(to));
        if !double_area.is_finite() || double_area.abs() <= 1e-12 * span * span {
            return Err(ProfileError::ArcCollinear);
        }
        let squared = |point: Point2| point.x * point.x + point.y * point.y;
        let centre = Point2::new(
            (squared(from) * (through.y - to.y)
                + squared(through) * (to.y - from.y)
                + squared(to) * (from.y - through.y))
                / double_area,
            (squared(from) * (to.x - through.x)
                + squared(through) * (from.x - to.x)
                + squared(to) * (through.x - from.x))
                / double_area,
        );
        let radius = centre.distance(from);
        if !radius.is_finite() || radius <= 0.0 {
            return Err(ProfileError::ArcRadius);
        }
        // The direction the three points are written in decides which of the two arcs
        // between the endpoints is described.
        let turn = if (through.x - from.x) * (to.y - through.y)
            - (through.y - from.y) * (to.x - through.x)
            > 0.0
        {
            Turn::Ccw
        } else {
            Turn::Cw
        };
        Ok(Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        })
    }

    /// Where the segment begins.
    pub fn start(&self) -> Point2 {
        match *self {
            Segment::Line { from, .. } | Segment::Arc { from, .. } => from,
        }
    }

    /// Where it ends.
    pub fn end(&self) -> Point2 {
        match *self {
            Segment::Line { to, .. } | Segment::Arc { to, .. } => to,
        }
    }

    /// The signed sweep of an arc, or zero for a line. Sign follows [`Turn`].
    pub fn sweep(&self) -> f64 {
        match *self {
            Segment::Line { .. } => 0.0,
            Segment::Arc {
                centre,
                from,
                to,
                turn,
                ..
            } => arc_sweep(centre, from, to, turn),
        }
    }

    /// The segment's own contribution to `½∮(x dy − y dx)`.
    ///
    /// Closed form for both kinds: the trapezoid term for a line, the
    /// `r²(θ − sin θ)` term for an arc. Nothing is sampled, so a profile's area is
    /// exact and so is everything computed from it.
    fn area_term(&self) -> f64 {
        match *self {
            Segment::Line { from, to } => 0.5 * (from.x * to.y - to.x * from.y),
            Segment::Arc {
                centre,
                radius,
                from,
                to,
                turn,
            } => {
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let a1 = a0 + arc_sweep(centre, from, to, turn);
                0.5 * (radius * centre.x * (a1.sin() - a0.sin())
                    - radius * centre.y * (a1.cos() - a0.cos())
                    + radius * radius * (a1 - a0))
            }
        }
    }
}

/// Why a loop is not a profile.
///
/// Each reason is separate because "the profile bounds no region" told a person
/// nothing: an open loop, an arc whose end is off its circle and a loop drawn the wrong
/// way round are three different mistakes with three different fixes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileError {
    /// No segments at all.
    Empty,
    /// The last segment does not end where the first began.
    NotClosed,
    /// A segment of zero length.
    ZeroLengthSegment,
    /// An arc whose radius is not a positive number.
    ArcRadius,
    /// An arc whose endpoint is not on its own circle.
    ArcOffCircle,
    /// Three points on a line, which sit on no circle.
    ArcCollinear,
    /// An arc that sweeps more than half a turn without being the whole circle.
    ArcSweep,
    /// A loop that runs clockwise, so its area and normals point inwards.
    NotOriented,
    /// A loop that bounds no area.
    NoArea,
    /// A hole drawn the same way round as the outer boundary.
    HoleOrientation,
    /// One loop that crosses or touches itself.
    SelfCrossing,
    /// A hole that is not wholly inside the outer boundary.
    HoleOutside,
    /// Two loops that cross or touch each other.
    LoopsCross,
    /// A hole inside another hole.
    HoleInsideHole,
}

impl ProfileError {
    /// The sentence a person reads.
    pub fn words(self) -> &'static str {
        match self {
            ProfileError::Empty => "the profile has no segments",
            ProfileError::NotClosed => {
                "the profile is not closed: its last segment does not end where the first began"
            }
            ProfileError::ZeroLengthSegment => "the profile has a segment of zero length",
            ProfileError::ArcRadius => "an arc in the profile has no positive radius",
            ProfileError::ArcOffCircle => "an arc's endpoint is not on its own circle",
            ProfileError::ArcCollinear => "three points on a line are a segment, not an arc",
            ProfileError::ArcSweep => "an arc sweeps more than a half turn; write it as two arcs",
            ProfileError::NotOriented => {
                "the profile runs clockwise; reverse it so its area is positive"
            }
            ProfileError::NoArea => "the profile bounds no area",
            ProfileError::HoleOrientation => {
                "a hole runs the same way round as the outer boundary; a hole must be \
                 written clockwise"
            }
            ProfileError::SelfCrossing => "the profile crosses itself",
            ProfileError::HoleOutside => "a hole is not entirely inside the outer boundary",
            ProfileError::LoopsCross => "two loops of the profile cross or touch",
            ProfileError::HoleInsideHole => "a hole lies inside another hole",
        }
    }
}

/// The directed segment addressed by a sketch arc edit, including the closing edge.
pub fn outline_segment(points: &[[f64; 2]], from: [f64; 2], to: [f64; 2]) -> Option<usize> {
    let same =
        |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() <= 1e-9 && (a[1] - b[1]).abs() <= 1e-9;
    let count = points.len();
    (0..count).find(|after| same(points[*after], from) && same(points[(after + 1) % count], to))
}

/// A closed region: one outer loop, and any number of holes inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// `loops[0]` is the outer boundary; each later loop is a hole.
    loops: Vec<Vec<Segment>>,
}

/// How closely two points must agree to count as the same point.
fn same(a: Point2, b: Point2) -> bool {
    a.distance(b) <= 1e-9 * (1.0 + a.x.abs().max(a.y.abs()).max(b.x.abs()).max(b.y.abs()))
}

impl Profile {
    /// A profile from segments given in order, each starting where the last ended.
    pub fn from_segments(segments: Vec<Segment>) -> Self {
        Self {
            loops: vec![segments],
        }
    }

    /// A profile from a polyline of points, closed back to the first.
    ///
    /// The loop is built from the points and then checked by the same rules as any other
    /// profile, so a drawn polyline is refused for the reason it is wrong — too few
    /// points, a repeated point, a loop that crosses itself, a loop drawn the wrong way
    /// round — rather than assumed to bound a region.
    pub fn polyline(points: &[Point2]) -> Result<Self, ProfileError> {
        if points.len() < 3 {
            // One or two points cannot bound a region; no segments is its own case.
            return Err(if points.is_empty() {
                ProfileError::Empty
            } else {
                ProfileError::NoArea
            });
        }
        let segments = (0..points.len())
            .map(|index| {
                let from = points[index];
                let to = points[(index + 1) % points.len()];
                Segment::Line { from, to }
            })
            .collect();
        let profile = Self::from_segments(segments);
        profile.check()?;
        Ok(profile)
    }

    /// A profile from an outer loop followed by its holes, in that order.
    pub fn from_loops(loops: Vec<Vec<Segment>>) -> Self {
        Self { loops }
    }

    /// The rectangle its points and arcs span: `([min_x, min_y], [max_x, max_y])`.
    ///
    /// An arc's extremes are included as its centre plus or minus its radius, which is
    /// the enclosing box of the circle the arc lies on: close enough to be a bound, and
    /// cheap.
    pub fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        let mut take = |point: Point2| {
            low[0] = low[0].min(point.x);
            low[1] = low[1].min(point.y);
            high[0] = high[0].max(point.x);
            high[1] = high[1].max(point.y);
        };
        for loop_ in &self.loops {
            for segment in loop_ {
                take(segment.start());
                take(segment.end());
                if let Segment::Arc { centre, radius, .. } = segment {
                    take(Point2::new(centre.x - radius, centre.y - radius));
                    take(Point2::new(centre.x + radius, centre.y + radius));
                }
            }
        }
        if !low[0].is_finite() {
            return ([0.0, 0.0], [0.0, 0.0]);
        }
        (low, high)
    }

    /// The same outer boundary with these holes punched through it.
    pub fn with_holes(mut self, holes: Vec<Vec<Segment>>) -> Self {
        self.loops.extend(holes);
        self
    }

    /// Every loop: the outer boundary first, then the holes.
    pub fn loops(&self) -> &[Vec<Segment>] {
        &self.loops
    }

    /// The hole loops, in the order they were given.
    pub fn holes(&self) -> &[Vec<Segment>] {
        if self.loops.len() > 1 {
            &self.loops[1..]
        } else {
            &[]
        }
    }

    /// A rectangle centred on the origin: four lines.
    pub fn rectangle(width: f64, height: f64) -> Self {
        let (w, h) = (width * 0.5, height * 0.5);
        let corners = [
            Point2::new(-w, -h),
            Point2::new(w, -h),
            Point2::new(w, h),
            Point2::new(-w, h),
        ];
        let segments = (0..4)
            .map(|i| Segment::Line {
                from: corners[i],
                to: corners[(i + 1) % 4],
            })
            .collect();
        Self {
            loops: vec![segments],
        }
    }

    /// A circle centred on the origin: one full arc.
    pub fn circle(radius: f64) -> Self {
        let start = Point2::new(radius, 0.0);
        Self {
            loops: vec![vec![Segment::Arc {
                centre: Point2::new(0.0, 0.0),
                radius,
                from: start,
                to: start,
                turn: Turn::Ccw,
            }]],
        }
    }

    /// A slot along x: two lines and two semicircular ends.
    ///
    /// `length` is the overall length end to end and `width` the diameter of the
    /// ends, which is how a person states a slot.
    pub fn slot(length: f64, width: f64) -> Self {
        let r = width * 0.5;
        let (left, right) = (-length * 0.5 + r, length * 0.5 - r);
        let segments = vec![
            Segment::Line {
                from: Point2::new(left, -r),
                to: Point2::new(right, -r),
            },
            Segment::Arc {
                centre: Point2::new(right, 0.0),
                radius: r,
                from: Point2::new(right, -r),
                to: Point2::new(right, r),
                turn: Turn::Ccw,
            },
            Segment::Line {
                from: Point2::new(right, r),
                to: Point2::new(left, r),
            },
            Segment::Arc {
                centre: Point2::new(left, 0.0),
                radius: r,
                from: Point2::new(left, r),
                to: Point2::new(left, -r),
                turn: Turn::Ccw,
            },
        ];
        Self {
            loops: vec![segments],
        }
    }

    /// The outer boundary's segments, in order.
    pub fn segments(&self) -> &[Segment] {
        &self.loops[0]
    }

    /// Whether every loop closes on itself.
    pub fn is_closed(&self) -> bool {
        self.loops
            .iter()
            .all(|loop_| match (loop_.first(), loop_.last()) {
                (Some(first), Some(last)) => same(first.start(), last.end()),
                _ => false,
            })
    }

    /// The area the profile bounds, signed: positive when the outer loop runs
    /// counter-clockwise and the holes run clockwise.
    pub fn signed_area(&self) -> f64 {
        self.loops.iter().map(|loop_| loop_area(loop_)).sum()
    }

    /// The area the profile bounds, as a magnitude: outer minus its holes.
    pub fn area(&self) -> f64 {
        self.signed_area().abs()
    }

    /// The first structural problem with the profile, or `Ok` if there is none.
    ///
    /// The outer loop is checked for its own shape, then every hole for its own, and
    /// then the loops against each other: a hole must run clockwise, must lie wholly
    /// inside the outer boundary, must not cross it or another hole, and must not sit
    /// inside another hole.
    pub fn check(&self) -> Result<(), ProfileError> {
        if self.loops.is_empty() || self.loops[0].is_empty() {
            return Err(ProfileError::Empty);
        }
        for loop_ in &self.loops {
            check_loop(loop_)?;
        }
        let outer = self.signed_area_of(0);
        if outer < 0.0 {
            return Err(ProfileError::NotOriented);
        }
        for (index, hole) in self.loops.iter().enumerate().skip(1) {
            let _ = hole;
            if self.signed_area_of(index) > 0.0 {
                return Err(ProfileError::HoleOrientation);
            }
        }
        for a in 0..self.loops.len() {
            for b in (a + 1)..self.loops.len() {
                if loops_cross(&self.loops[a], &self.loops[b]) {
                    return Err(ProfileError::LoopsCross);
                }
            }
        }
        for index in 1..self.loops.len() {
            let hole = &self.loops[index];
            let point = hole[0].start();
            if !inside_loop(point, &self.loops[0]) {
                return Err(ProfileError::HoleOutside);
            }
            for other in &self.loops[(index + 1)..] {
                if inside_loop(point, other) || inside_loop(other[0].start(), hole) {
                    return Err(ProfileError::HoleInsideHole);
                }
            }
        }
        Ok(())
    }

    fn signed_area_of(&self, index: usize) -> f64 {
        loop_area(&self.loops[index])
    }

    /// Whether the loop bounds a region at all.
    pub fn is_valid(&self) -> bool {
        self.check().is_ok()
    }

    /// The rectangle this loop is, if it is one centred on the origin.
    pub fn as_rectangle(&self) -> Option<(f64, f64)> {
        if self.loops.len() != 1
            || self.segments().len() != 4
            || !self
                .segments()
                .iter()
                .all(|s| matches!(s, Segment::Line { .. }))
        {
            return None;
        }
        let (mut min_x, mut max_x) = (f64::MAX, f64::MIN);
        let (mut min_y, mut max_y) = (f64::MAX, f64::MIN);
        for segment in self.segments() {
            let (from, to) = (segment.start(), segment.end());
            let axis_aligned = (from.x - to.x).abs() <= 1e-12 || (from.y - to.y).abs() <= 1e-12;
            if !axis_aligned {
                return None;
            }
            for point in [from, to] {
                min_x = min_x.min(point.x);
                max_x = max_x.max(point.x);
                min_y = min_y.min(point.y);
                max_y = max_y.max(point.y);
            }
        }
        let centred = (min_x + max_x).abs() <= 1e-12 && (min_y + max_y).abs() <= 1e-12;
        if !centred || max_x <= min_x || max_y <= min_y {
            return None;
        }
        Some((max_x - min_x, max_y - min_y))
    }

    /// The circle this loop is, if it is one centred on the origin.
    pub fn as_circle(&self) -> Option<f64> {
        if self.loops.len() != 1 {
            return None;
        }
        match self.segments() {
            [
                Segment::Arc {
                    centre,
                    radius,
                    turn,
                    ..
                },
            ] => {
                let full = (self.segments()[0].sweep().abs() - FULL_TURN).abs() <= 1e-12;
                let at_origin = centre.x.abs() <= 1e-12 && centre.y.abs() <= 1e-12;
                if full && at_origin && *radius > 0.0 {
                    let _ = turn;
                    Some(*radius)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

/// The signed area one loop bounds, through its own segment integrals.
fn loop_area(segments: &[Segment]) -> f64 {
    segments.iter().map(|segment| segment.area_term()).sum()
}

/// The structural checks a single loop must pass on its own.
fn check_loop(segments: &[Segment]) -> Result<(), ProfileError> {
    if segments.is_empty() {
        return Err(ProfileError::Empty);
    }
    let closes = matches!((segments.first(), segments.last()),
        (Some(first), Some(last)) if same(first.start(), last.end()));
    if !closes {
        return Err(ProfileError::NotClosed);
    }
    for (i, segment) in segments.iter().enumerate() {
        match *segment {
            Segment::Line { from, to } => {
                if !from.x.is_finite()
                    || !from.y.is_finite()
                    || !to.x.is_finite()
                    || !to.y.is_finite()
                    || same(from, to)
                {
                    return Err(ProfileError::ZeroLengthSegment);
                }
            }
            Segment::Arc {
                centre,
                radius,
                from,
                to,
                ..
            } => {
                if !radius.is_finite() || radius <= 0.0 {
                    return Err(ProfileError::ArcRadius);
                }
                let tolerance = 1e-9 * (1.0 + radius);
                if (from.distance(centre) - radius).abs() > tolerance
                    || (to.distance(centre) - radius).abs() > tolerance
                {
                    return Err(ProfileError::ArcOffCircle);
                }
                let magnitude = segment.sweep().abs();
                if magnitude <= 0.0 || magnitude > FULL_TURN + 1e-12 {
                    return Err(ProfileError::ArcSweep);
                }
                if magnitude > HALF_TURN + 1e-12 && (magnitude - FULL_TURN).abs() > 1e-12 {
                    return Err(ProfileError::ArcSweep);
                }
            }
        }
        let next = &segments[(i + 1) % segments.len()];
        if !same(segment.end(), next.start()) {
            return Err(ProfileError::NotClosed);
        }
    }
    let area = loop_area(segments);
    if !area.is_finite() || area == 0.0 {
        return Err(ProfileError::NoArea);
    }
    // A loop may meet itself only at its own corners; any other meeting is a crossing.
    let count = segments.len();
    if count > 2 {
        for i in 0..count {
            for j in (i + 1)..count {
                let adjacent = j == i + 1 || (i == 0 && j == count - 1);
                if adjacent {
                    continue;
                }
                if segments_meet(&segments[i], &segments[j]) {
                    return Err(ProfileError::SelfCrossing);
                }
            }
        }
    }
    Ok(())
}

/// How close two curves must be to count as touching.
const TOUCH: f64 = 1e-9;

fn cross2(a: Point2, b: Point2) -> f64 {
    a.x * b.y - a.y * b.x
}

fn dot2(a: Point2, b: Point2) -> f64 {
    a.x * b.x + a.y * b.y
}

fn sub2(a: Point2, b: Point2) -> Point2 {
    Point2::new(a.x - b.x, a.y - b.y)
}

/// The start angle of a segment's arc, in the sense its sweep is measured.
fn arc_start(segment: &Segment) -> f64 {
    match *segment {
        Segment::Arc { centre, from, .. } => (from.y - centre.y).atan2(from.x - centre.x),
        Segment::Line { .. } => 0.0,
    }
}

fn within_arc(centre: Point2, point: Point2, start: f64, sweep: f64) -> bool {
    let angle = (point.y - centre.y).atan2(point.x - centre.x);
    let mut delta = angle - start;
    if sweep >= 0.0 {
        while delta < 0.0 {
            delta += FULL_TURN;
        }
        delta <= sweep + TOUCH
    } else {
        while delta > 0.0 {
            delta -= FULL_TURN;
        }
        delta >= sweep - TOUCH
    }
}

fn point_on_line(from: Point2, to: Point2, t: f64) -> Point2 {
    Point2::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t)
}

/// Where two straight segments meet, touching included.
fn lines_meet(a: &Segment, b: &Segment) -> bool {
    let (Segment::Line { from: p, to: p2 }, Segment::Line { from: q, to: q2 }) = (*a, *b) else {
        return false;
    };
    let r = sub2(p2, p);
    let s = sub2(q2, q);
    let denominator = cross2(r, s);
    if denominator.abs() <= 1e-12 {
        if cross2(sub2(q, p), r).abs() > TOUCH {
            return false;
        }
        let rr = dot2(r, r);
        if rr <= 0.0 {
            return false;
        }
        let t0 = dot2(sub2(q, p), r) / rr;
        let t1 = dot2(sub2(q2, p), r) / rr;
        let (low, high) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
        return high > TOUCH && low < 1.0 - TOUCH;
    }
    let t = cross2(sub2(q, p), s) / denominator;
    let u = cross2(sub2(q, p), r) / denominator;
    (-TOUCH..=1.0 + TOUCH).contains(&t) && (-TOUCH..=1.0 + TOUCH).contains(&u)
}

/// Where a straight segment meets an arc, touching included.
fn line_meets_arc(line: &Segment, arc: &Segment) -> bool {
    let (Segment::Line { from, to }, Segment::Arc { centre, radius, .. }) = (*line, *arc) else {
        return false;
    };
    let d = sub2(to, from);
    let f = sub2(from, centre);
    let a = dot2(d, d);
    if a <= 0.0 {
        return false;
    }
    let b = 2.0 * dot2(f, d);
    let c = dot2(f, f) - radius * radius;
    let discriminant = b * b - 4.0 * a * c;
    if discriminant < -TOUCH {
        return false;
    }
    let start = arc_start(arc);
    let sweep = arc.sweep();
    let root = discriminant.max(0.0).sqrt();
    for t in [(-b - root) / (2.0 * a), (-b + root) / (2.0 * a)] {
        if (-TOUCH..=1.0 + TOUCH).contains(&t)
            && within_arc(centre, point_on_line(from, to, t), start, sweep)
        {
            return true;
        }
    }
    false
}

/// Where two arcs meet, touching included.
fn arcs_meet(a: &Segment, b: &Segment) -> bool {
    let (
        Segment::Arc {
            centre: c0,
            radius: r0,
            ..
        },
        Segment::Arc {
            centre: c1,
            radius: r1,
            ..
        },
    ) = (*a, *b)
    else {
        return false;
    };
    let delta = sub2(c1, c0);
    let distance = dot2(delta, delta).sqrt();
    if distance <= TOUCH {
        if (r0 - r1).abs() > TOUCH {
            return false;
        }
        let (start0, sweep0) = (arc_start(a), a.sweep());
        let (start1, sweep1) = (arc_start(b), b.sweep());
        return within_arc(c0, a.start(), start1, sweep1)
            || within_arc(c0, a.end(), start1, sweep1)
            || within_arc(c0, b.start(), start0, sweep0)
            || within_arc(c0, b.end(), start0, sweep0);
    }
    if distance > r0 + r1 + TOUCH || distance < (r0 - r1).abs() - TOUCH {
        return false;
    }
    let along = (r0 * r0 - r1 * r1 + distance * distance) / (2.0 * distance);
    let height_sq = r0 * r0 - along * along;
    if height_sq < -TOUCH {
        return false;
    }
    let base = Point2::new(
        c0.x + delta.x * along / distance,
        c0.y + delta.y * along / distance,
    );
    let height = height_sq.max(0.0).sqrt();
    let offset = Point2::new(-delta.y * height / distance, delta.x * height / distance);
    let (start0, sweep0) = (arc_start(a), a.sweep());
    let (start1, sweep1) = (arc_start(b), b.sweep());
    for point in [
        Point2::new(base.x + offset.x, base.y + offset.y),
        Point2::new(base.x - offset.x, base.y - offset.y),
    ] {
        if within_arc(c0, point, start0, sweep0) && within_arc(c1, point, start1, sweep1) {
            return true;
        }
    }
    false
}

fn segments_meet(a: &Segment, b: &Segment) -> bool {
    match (a, b) {
        (Segment::Line { .. }, Segment::Line { .. }) => lines_meet(a, b),
        (Segment::Line { .. }, Segment::Arc { .. }) => line_meets_arc(a, b),
        (Segment::Arc { .. }, Segment::Line { .. }) => line_meets_arc(b, a),
        (Segment::Arc { .. }, Segment::Arc { .. }) => arcs_meet(a, b),
    }
}

/// Whether two whole loops meet anywhere.
fn loops_cross(a: &[Segment], b: &[Segment]) -> bool {
    for left in a {
        for right in b {
            if segments_meet(left, right) {
                return true;
            }
        }
    }
    false
}

/// How many times a ray to the right of a point crosses one segment.
fn ray_crossings(point: Point2, segment: &Segment) -> usize {
    match *segment {
        Segment::Line { from, to } => {
            let (y0, y1) = (from.y, to.y);
            let straddles = (y0 > point.y) != (y1 > point.y);
            if !straddles {
                return 0;
            }
            let t = (point.y - y0) / (y1 - y0);
            let x = from.x + (to.x - from.x) * t;
            usize::from(x > point.x)
        }
        Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } => {
            let dy = point.y - centre.y;
            let disc = radius * radius - dy * dy;
            if disc < 0.0 {
                return 0;
            }
            let root = disc.sqrt();
            let start = (from.y - centre.y).atan2(from.x - centre.x);
            let sweep = Segment::Arc {
                centre,
                radius,
                from,
                to,
                turn,
            }
            .sweep();
            [centre.x - root, centre.x + root]
                .into_iter()
                .filter(|x| *x > point.x)
                .filter(|x| within_arc(centre, Point2::new(*x, point.y), start, sweep))
                .count()
        }
    }
}

/// Whether a point lies inside a closed loop, by counting ray crossings.
fn inside_loop(point: Point2, loop_: &[Segment]) -> bool {
    // Nudge the probe point off any vertex or horizontal run, so a ray that grazes a
    // corner cannot be counted twice.
    let probe = Point2::new(point.x + TOUCH, point.y + TOUCH * (1.0 + point.y.abs()));
    let crossings: usize = loop_.iter().map(|s| ray_crossings(probe, s)).sum();
    crossings % 2 == 1
}

/// Pure-model 2D NURBS / B-spline descriptor authored inside a sketch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SketchSpline {
    /// Optional persistent sketch entity identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Polynomial degree (`1..=control_points.len() - 1`).
    pub degree: usize,
    /// Control points in the sketch plane.
    pub control_points: Vec<Point2>,
    /// Strictly positive rational weights, one per control point.
    pub weights: Vec<f64>,
    /// Non-decreasing knot vector of length `control_points.len() + degree + 1`.
    pub knots: Vec<f64>,
}

impl SketchSpline {
    /// Construct and validate an explicit rational B-spline in 2D sketch coordinates.
    pub fn new(
        id: Option<String>,
        degree: usize,
        control_points: Vec<Point2>,
        weights: Vec<f64>,
        knots: Vec<f64>,
    ) -> Result<Self, NurbsError> {
        let spline = Self {
            id,
            degree,
            control_points,
            weights,
            knots,
        };
        spline.validate_nurbs()?;
        Ok(spline)
    }

    /// Construct a polynomial B-spline with unit weights and clamped uniform knots on `[0.0, 1.0]`.
    pub fn uniform(
        id: Option<String>,
        degree: usize,
        control_points: Vec<Point2>,
    ) -> Result<Self, NurbsError> {
        if degree == 0 {
            return Err(NurbsError::Degree);
        }
        let count = control_points.len();
        if count <= degree {
            return Err(NurbsError::TooFewControlPoints { direction: "curve" });
        }
        let weights = vec![1.0; count];
        let mut knots = Vec::with_capacity(count + degree + 1);
        knots.extend(std::iter::repeat_n(0.0, degree + 1));
        let spans = count - degree;
        for idx in 1..spans {
            knots.push(idx as f64 / spans as f64);
        }
        knots.extend(std::iter::repeat_n(1.0, degree + 1));
        Self::new(id, degree, control_points, weights, knots)
    }

    /// Lift the 2D control points onto the `z = 0` plane as a [`NurbsCurve`].
    pub fn to_nurbs_curve(&self) -> NurbsCurve {
        NurbsCurve {
            degree: self.degree,
            control: self
                .control_points
                .iter()
                .map(|point| Point3::new(point.x, point.y, 0.0))
                .collect(),
            weights: self.weights.clone(),
            knots: self.knots.clone(),
        }
    }

    /// Validate the underlying NURBS curve parameters.
    pub fn validate_nurbs(&self) -> Result<(), NurbsError> {
        self.to_nurbs_curve().validate()
    }

    /// Validate optional `id` and underlying NURBS curve invariants.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(id) = &self.id
            && id.trim().is_empty()
        {
            return Err("sketch spline `id` must not be empty when provided".to_owned());
        }
        self.validate_nurbs().map_err(|err| err.to_string())
    }

    /// Useful parameter interval from the knot vector.
    pub fn domain(&self) -> [f64; 2] {
        self.to_nurbs_curve().domain()
    }

    /// Evaluate the spline at normalized parameter `t in [0.0, 1.0]`.
    pub fn point_at(&self, t: f64) -> Point2 {
        let [low, high] = self.domain();
        let point = self
            .to_nurbs_curve()
            .point_at(low + (high - low) * t.clamp(0.0, 1.0));
        Point2::new(point.x, point.y)
    }

    /// Sample `segments + 1` points evenly in normalized parameter `t in [0.0, 1.0]`.
    pub fn sample(&self, segments: usize) -> Vec<Point2> {
        let steps = segments.max(1);
        (0..=steps)
            .map(|idx| self.point_at(idx as f64 / steps as f64))
            .collect()
    }
}

/// A source B-Rep edge whose projected endpoints can drive outline vertices.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileProjection {
    pub entity: String,
    pub edge: u64,
    pub vertices: [Option<usize>; 2],
}

/// Resolve each owned endpoint once before the outline is solved or extruded.
pub fn projected_points(
    mut points: Vec<[f64; 2]>,
    projections: &[ProfileProjection],
    mut resolve: impl FnMut(&ProfileProjection) -> Result<[Point2; 2], String>,
) -> Result<Vec<[f64; 2]>, String> {
    let mut claimed = std::collections::BTreeSet::new();
    for projection in projections {
        for (vertex, point) in projection.vertices.into_iter().zip(resolve(projection)?) {
            let Some(vertex) = vertex else { continue };
            if !claimed.insert(vertex) {
                return Err(format!("profile vertex {vertex} already has a projection"));
            }
            *points
                .get_mut(vertex)
                .ok_or_else(|| format!("projected profile vertex {vertex} is out of bounds"))? =
                [point.x, point.y];
        }
    }
    Ok(points)
}

/// Associative reference geometry projected from a 3D edge onto a sketch plane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectedEdgeLink {
    /// Optional persistent sketch entity identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Source 3D body or feature entity identity.
    pub entity: String,
    /// Persistent B-Rep edge identity on the source feature.
    pub edge: u64,
    /// Sampled 2D polyline points along the projected edge in sketch coordinates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Point2>,
    /// Optional exact 2D line/arc segments representing the projected edge.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<Segment>,
}

impl ProjectedEdgeLink {
    /// Construct and validate an associative projected edge link.
    pub fn new(
        id: Option<String>,
        entity: impl Into<String>,
        edge: u64,
        points: Vec<Point2>,
        segments: Vec<Segment>,
    ) -> Result<Self, String> {
        let link = Self {
            id,
            entity: entity.into(),
            edge,
            points,
            segments,
        };
        link.validate()?;
        Ok(link)
    }

    /// Validate entity provenance, optional id, and finite 2D point/segment geometry.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(id) = &self.id
            && id.trim().is_empty()
        {
            return Err("projected edge link `id` must not be empty when provided".to_owned());
        }
        if self.entity.trim().is_empty() {
            return Err("projected edge link `entity` must not be empty".to_owned());
        }
        if self.points.is_empty() && self.segments.is_empty() {
            return Err(
                "projected edge link requires at least one point or segment descriptor".to_owned(),
            );
        }
        for point in &self.points {
            if !point.x.is_finite() || !point.y.is_finite() {
                return Err("projected edge link points must be finite".to_owned());
            }
        }
        for segment in &self.segments {
            match *segment {
                Segment::Line { from, to } => {
                    if !(from.x.is_finite()
                        && from.y.is_finite()
                        && to.x.is_finite()
                        && to.y.is_finite())
                    {
                        return Err("projected edge link line segment must be finite".to_owned());
                    }
                }
                Segment::Arc {
                    centre,
                    radius,
                    from,
                    to,
                    ..
                } => {
                    if !(centre.x.is_finite()
                        && centre.y.is_finite()
                        && from.x.is_finite()
                        && from.y.is_finite()
                        && to.x.is_finite()
                        && to.y.is_finite()
                        && radius.is_finite()
                        && radius > 0.0)
                    {
                        return Err(
                            "projected edge link arc segment must have finite coordinates and positive radius"
                                .to_owned(),
                        );
                    }
                }
            }
        }
        Ok(())
    }
}
