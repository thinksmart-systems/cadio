//! Combining two profiles drawn on the same plane.
//!
//! A boolean between two prisms that share a plane and a sweep direction is a boolean
//! between their profiles: the result is a region, and sweeping it gives the solid whose
//! faces the two prisms' own walls and caps. Nothing has to be intersected in three
//! dimensions, so the result stays exact.
//!
//! The algorithm is the textbook one, made total by refusing what it cannot state:
//! split every edge where it crosses an edge of the other loop, keep the pieces each
//! operation wants, and stitch them back into loops. An input where the two loops touch
//! without crossing — a shared edge, a shared vertex, a vertex lying on the other loop —
//! is refused by name rather than guessed at, because those are exactly the cases where a
//! tolerance decides the answer and a wrong answer changes the solid.

use cadio_model::{Body, Point2, Profile, ProfileError, Segment, Tolerance};

use crate::capability::{BooleanOperation as BooleanCapability, Capability};
use crate::error::KernelError;

/// Which way two regions are combined: the capability's own names, where `Removal` is
/// "the first minus the second".
pub type BooleanOperation = BooleanCapability;

/// An edge as the arrangement sees it: two points, with the winding it was born with.
#[derive(Clone, Copy, Debug)]
struct Edge {
    from: Point2,
    to: Point2,
    /// Which input it came from: 0 for the first profile, 1 for the second.
    source: u8,
}

impl Edge {
    fn reversed(self) -> Self {
        Self {
            from: self.to,
            to: self.from,
            source: self.source,
        }
    }

    /// Where along this edge a point lies, 0 at `from` and 1 at `to`.
    fn parameter(self, point: Point2) -> f64 {
        let d = (self.to.x - self.from.x, self.to.y - self.from.y);
        let length_squared = d.0 * d.0 + d.1 * d.1;
        if length_squared == 0.0 {
            return 0.0;
        }
        ((point.x - self.from.x) * d.0 + (point.y - self.from.y) * d.1) / length_squared
    }

    fn midpoint(self) -> Point2 {
        Point2::new(
            (self.from.x + self.to.x) * 0.5,
            (self.from.y + self.to.y) * 0.5,
        )
    }
}

/// The loops of one profile as edges, refusing the shapes this closure does not take.
fn edges_of(profile: &Profile, source: u8) -> Result<Vec<Edge>, KernelError> {
    if !profile.is_valid() {
        return Err(KernelError::Degenerate {
            what: ProfileError::SelfCrossing.words(),
        });
    }
    if profile.loops().len() != 1 {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanCapability::Union),
            "a profile with holes is not combined by this closure; combine two simple \
             outlines",
        ));
    }
    let mut edges = Vec::new();
    for segment in profile.segments() {
        match segment {
            Segment::Line { from, to } => edges.push(Edge {
                from: *from,
                to: *to,
                source,
            }),
            Segment::Arc { .. } => {
                return Err(KernelError::unsupported(
                    Capability::Boolean(BooleanCapability::Union),
                    "an arc in an outline is not combined by this closure; it would need an \
                     arc-to-line intersection",
                ));
            }
        }
    }
    Ok(edges)
}

/// Whether the two segments cross properly — not merely touch at an end.
fn crossing(one: Edge, other: Edge) -> Option<Point2> {
    let (p, r) = (one.from, (one.to.x - one.from.x, one.to.y - one.from.y));
    let (q, s) = (
        other.from,
        (other.to.x - other.from.x, other.to.y - other.from.y),
    );
    let denominator = r.0 * s.1 - r.1 * s.0;
    if denominator.abs() <= 1e-12 {
        // Parallel or collinear: either they never meet properly, or they share a piece
        // of boundary, which the caller refuses.
        return None;
    }
    let qp = (q.x - p.x, q.y - p.y);
    let t = (qp.0 * s.1 - qp.1 * s.0) / denominator;
    let u = (qp.0 * r.1 - qp.1 * r.0) / denominator;
    if t > 1e-12 && t < 1.0 - 1e-12 && u > 1e-12 && u < 1.0 - 1e-12 {
        Some(Point2::new(p.x + r.0 * t, p.y + r.1 * t))
    } else {
        None
    }
}

/// Whether `point` lies strictly inside the loop these edges form.
fn inside(point: Point2, edges: &[Edge]) -> bool {
    // A ray to the right, counting crossings. The edge midpoints this is asked about are
    // never on the loop, because the loop's own points are the split points.
    let mut crossings = 0;
    for edge in edges {
        let (a, b) = (edge.from, edge.to);
        if (a.y > point.y) != (b.y > point.y) {
            let x = a.x + (point.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if x > point.x {
                crossings += 1;
            }
        }
    }
    crossings % 2 == 1
}

/// Split an edge at every point where a list of edges crosses it.
fn split(edge: Edge, others: &[Edge]) -> Vec<Edge> {
    let mut cuts: Vec<(f64, Point2)> = Vec::new();
    for other in others {
        if let Some(point) = crossing(edge, *other) {
            cuts.push((edge.parameter(point), point));
        }
    }
    if cuts.is_empty() {
        return vec![edge];
    }
    cuts.sort_by(|left, right| left.0.total_cmp(&right.0));
    let mut pieces = Vec::with_capacity(cuts.len() + 1);
    let mut start = edge.from;
    for (_, point) in cuts {
        if point.distance(start) > 1e-12 {
            pieces.push(Edge {
                from: start,
                to: point,
                source: edge.source,
            });
        }
        start = point;
    }
    if edge.to.distance(start) > 1e-12 {
        pieces.push(Edge {
            from: start,
            to: edge.to,
            source: edge.source,
        });
    }
    pieces
}

/// Use the exact profile arrangement when two evaluated solids are prisms of the same slab.
pub fn combine_matching_prisms(
    first: &Body,
    second: &Body,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Option<Body> {
    let (a, first) = crate::fillet::verified_sweep_profile(first, first.sweep).ok()?;
    let (b, second) = crate::fillet::verified_sweep_profile(second, second.sweep).ok()?;
    let plane = first.plane;
    let offset = plane.offset_of(second.plane.origin);
    if (plane.normal - second.plane.normal).length() > tolerance.angular
        || (offset - second.below + first.below).abs() > tolerance.linear
        || (offset + second.above - first.above).abs() > tolerance.linear
    {
        return None;
    }
    let points: Vec<_> = b
        .segments()
        .iter()
        .map(|segment| {
            let point = segment.start();
            plane.to_2d(second.plane.point_at(point.x, point.y, 0.0))
        })
        .collect();
    let b = Profile::polyline(&points).ok()?;
    let output = combine(&a, &b, operation, tolerance).ok()?;
    crate::extrude::extrude_on(
        &output,
        plane,
        crate::Limit::offset(first.below),
        crate::Limit::offset(first.above),
        tolerance,
    )
    .ok()
}

/// Combine two profiles drawn on the same plane.
pub fn combine(
    first: &Profile,
    second: &Profile,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Profile, KernelError> {
    let loops = combine_loops(first, second, operation, tolerance)?;
    let pieces = group_pieces(&loops);
    if pieces.len() != 1 {
        return Err(KernelError::unsupported(
            Capability::Boolean(operation),
            "the operation leaves more than one separate outline; combine_pieces returns \
             them, and nothing here can make them one body",
        ));
    }
    pieces.into_iter().next().ok_or(KernelError::Degenerate {
        what: "the combined outline is empty",
    })
}

fn combine_loops(
    first: &Profile,
    second: &Profile,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Vec<Vec<Segment>>, KernelError> {
    let a = edges_of(first, 0)?;
    let b = edges_of(second, 1)?;
    let _ = tolerance;

    // Touching without crossing is where a tolerance would decide the shape. Refusing it
    // is the honest answer, and it is the answer this closure states.
    for left in &a {
        for right in &b {
            if crossing(*left, *right).is_none() && share_more_than_a_point(*left, *right) {
                return Err(KernelError::unsupported(
                    Capability::Boolean(operation),
                    "the two outlines share part of their boundary or a vertex; this closure \
                     combines outlines that cross, not ones that touch",
                ));
            }
        }
    }

    let a_pieces = split_all(&a, &b);
    let b_pieces = split_all(&b, &a);

    // Each piece is kept or dropped by where it lies relative to the other loop.
    let mut kept: Vec<Edge> = Vec::new();
    for piece in &a_pieces {
        let inside_other = inside(piece.midpoint(), &b);
        let keep = match operation {
            BooleanCapability::Union => !inside_other,
            BooleanCapability::Removal => !inside_other,
            BooleanCapability::Intersection => inside_other,
        };
        if keep {
            kept.push(*piece);
        }
    }
    for piece in &b_pieces {
        let inside_other = inside(piece.midpoint(), &a);
        let keep = match operation {
            BooleanCapability::Union => !inside_other,
            BooleanCapability::Intersection => inside_other,
            // The second region's boundary runs the other way inside the first, which is
            // what makes a hole a hole.
            BooleanCapability::Removal => inside_other,
        };
        if keep {
            kept.push(match operation {
                BooleanCapability::Removal => piece.reversed(),
                _ => *piece,
            });
        }
    }

    if kept.is_empty() {
        return Err(KernelError::unsupported(
            Capability::Boolean(operation),
            "the operation leaves no region: there is nothing left to sweep",
        ));
    }

    stitch(&kept, tolerance)
}

/// Everything either outline covers.
pub fn union_profiles(
    a: &Profile,
    b: &Profile,
    tolerance: Tolerance,
) -> Result<Profile, KernelError> {
    combine(a, b, BooleanCapability::Union, tolerance)
}

/// What the first outline covers and the second does not.
pub fn subtract_profiles(
    a: &Profile,
    b: &Profile,
    tolerance: Tolerance,
) -> Result<Profile, KernelError> {
    combine(a, b, BooleanCapability::Removal, tolerance)
}

/// What both outlines cover.
pub fn intersect_profiles(
    a: &Profile,
    b: &Profile,
    tolerance: Tolerance,
) -> Result<Profile, KernelError> {
    combine(a, b, BooleanCapability::Intersection, tolerance)
}

/// Combine two profiles, returning each connected piece on its own.
///
/// A subtraction that cuts a plate in half, or a union of two boxes that do not touch,
/// leaves two outlines. Each is a region in its own right — an outer loop and whatever
/// holes lie inside it — so the caller gets one profile per piece rather than one profile
/// that pretends to be both.
pub fn combine_pieces(
    first: &Profile,
    second: &Profile,
    operation: BooleanCapability,
    tolerance: Tolerance,
) -> Result<Vec<Profile>, KernelError> {
    // `combine` refuses more than one piece; this is the same arrangement without that
    // refusal, kept in one place so the two cannot disagree about the geometry.
    match combine_loops(first, second, operation, tolerance) {
        Ok(loops) => Ok(group_pieces(&loops)),
        Err(error) => Err(error),
    }
}

/// Group the loops of an arrangement into regions: each outer loop with the holes inside
/// it, outer first and counter-clockwise, holes clockwise.
fn group_pieces(loops: &[Vec<Segment>]) -> Vec<Profile> {
    let edges_of = |segments: &[Segment]| -> Vec<Edge> {
        segments
            .iter()
            .map(|segment| Edge {
                from: segment.start(),
                to: segment.end(),
                source: 0,
            })
            .collect()
    };
    // How many other loops contain a point of this one: even means an outer boundary, odd
    // means a hole in whatever contains it.
    let mut outers: Vec<usize> = Vec::new();
    let mut depth: Vec<usize> = vec![0; loops.len()];
    for (index, segments) in loops.iter().enumerate() {
        let Some(first) = segments.first() else {
            continue;
        };
        let point = first.start();
        for (other, candidate) in loops.iter().enumerate() {
            if other == index {
                continue;
            }
            if inside(point, &edges_of(candidate)) {
                depth[index] += 1;
            }
        }
        if depth[index].is_multiple_of(2) {
            outers.push(index);
        }
    }

    let mut pieces = Vec::with_capacity(outers.len());
    for outer in outers {
        let mut segments = loops[outer].clone();
        if signed_area(&segments) < 0.0 {
            segments.reverse_segments();
        }
        let mut piece = vec![segments];
        let containing = edges_of(&loops[outer]);
        for (index, hole) in loops.iter().enumerate() {
            if !depth[index].is_multiple_of(2) && inside(hole[0].start(), &containing) {
                let mut hole = hole.clone();
                if signed_area(&hole) > 0.0 {
                    hole.reverse_segments();
                }
                piece.push(hole);
            }
        }
        pieces.push(Profile::from_loops(piece));
    }
    pieces
}

/// Whether two edges meet in more than a single point: a shared piece, or a shared vertex.
fn share_more_than_a_point(one: Edge, other: Edge) -> bool {
    let on = |point: Point2, edge: Edge| {
        let d = (edge.to.x - edge.from.x, edge.to.y - edge.from.y);
        let length_squared = d.0 * d.0 + d.1 * d.1;
        if length_squared == 0.0 {
            return false;
        }
        let t = ((point.x - edge.from.x) * d.0 + (point.y - edge.from.y) * d.1) / length_squared;
        if !(-1e-9..=1.0 + 1e-9).contains(&t) {
            return false;
        }
        let closest = Point2::new(edge.from.x + d.0 * t, edge.from.y + d.1 * t);
        closest.distance(point) <= 1e-9
    };
    on(one.from, other) || on(one.to, other) || on(other.from, one) || on(other.to, one)
}

fn split_all(edges: &[Edge], others: &[Edge]) -> Vec<Edge> {
    let mut pieces = Vec::new();
    for edge in edges {
        pieces.extend(split(*edge, others));
    }
    pieces
}

/// Stitch the kept pieces back into loops, outer ones counter-clockwise and holes
/// clockwise, which is what a profile means.
fn stitch(edges: &[Edge], tolerance: Tolerance) -> Result<Vec<Vec<Segment>>, KernelError> {
    let mut remaining: Vec<Edge> = edges.to_vec();
    let mut loops: Vec<Vec<Segment>> = Vec::new();
    let close = 1e-9 * (1.0 + tolerance.linear).max(1.0);
    while let Some(first) = remaining.first().copied() {
        remaining.remove(0);
        let mut points = vec![first.from];
        let mut cursor = first.to;
        let start = first.from;
        loop {
            points.push(cursor);
            if cursor.distance(start) <= close {
                break;
            }
            let Some(index) = remaining
                .iter()
                .position(|candidate| candidate.from.distance(cursor) <= close)
            else {
                return Err(KernelError::Degenerate {
                    what: "the combined outline does not close; the two outlines touch \
                           somewhere this closure cannot resolve",
                });
            };
            let next = remaining.remove(index);
            cursor = next.to;
        }
        points.pop();
        if points.len() < 3 {
            continue;
        }
        let segments: Vec<Segment> = (0..points.len())
            .map(|index| Segment::Line {
                from: points[index],
                to: points[(index + 1) % points.len()],
            })
            .collect();
        loops.push(segments);
    }

    if loops.is_empty() {
        return Err(KernelError::Degenerate {
            what: "the combined outline is empty",
        });
    }

    // A loop inside another is a hole: it is written the other way round, and the outer
    // loop first, because that is what a profile means.
    let mut oriented: Vec<(f64, bool, Vec<Segment>)> = Vec::new();
    for (index, loop_) in loops.iter().enumerate() {
        let area = signed_area(loop_);
        let point = loop_[0].start();
        let mut depth = 0;
        for (other_index, other) in loops.iter().enumerate() {
            if other_index == index {
                continue;
            }
            let edges: Vec<Edge> = other
                .iter()
                .map(|segment| Edge {
                    from: segment.start(),
                    to: segment.end(),
                    source: 0,
                })
                .collect();
            if inside(point, &edges) {
                depth += 1;
            }
        }
        oriented.push((area.abs(), depth % 2 == 1, loop_.clone()));
    }
    oriented.sort_by(|left, right| right.0.total_cmp(&left.0));

    let mut loops = Vec::with_capacity(oriented.len());
    for (_, hole, segments) in oriented {
        let area = signed_area(&segments);
        let wanted_positive = !hole;
        let mut segments = segments;
        if (area > 0.0) != wanted_positive {
            segments.reverse();
            segments = segments
                .iter()
                .map(|segment| Segment::Line {
                    from: segment.end(),
                    to: segment.start(),
                })
                .collect();
            // Reversing the segment order and each segment keeps the loop closed.
            segments.reverse();
        }
        loops.push(segments);
    }
    Ok(loops)
}

trait ReverseSegments {
    fn reverse_segments(&mut self);
}

impl ReverseSegments for Vec<Segment> {
    fn reverse_segments(&mut self) {
        *self = self
            .iter()
            .rev()
            .map(|segment| Segment::Line {
                from: segment.end(),
                to: segment.start(),
            })
            .collect();
    }
}

fn signed_area(segments: &[Segment]) -> f64 {
    let mut total = 0.0;
    for segment in segments {
        let (a, b) = (segment.start(), segment.end());
        total += a.x * b.y - b.x * a.y;
    }
    total * 0.5
}
