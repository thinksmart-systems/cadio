//! Pure 2D sketch geometry builders (`center_rect_points`, `slot_profile`),
//! closed-loop parallel offset (`offset_profile_loop`), 2D sketch patterns, and
//! 2D geometric constraints solved through [`cadio_kernel::constraint::SketchSystem2`]
//! with Jacobian-rank and DOF reporting.

use std::collections::{BTreeMap, BTreeSet};

use cadio_kernel::constraint::{
    ConstraintStatus as KernelConstraintStatus, Point2 as KernelPoint2, SketchSystem2, SolveOptions,
};
use cadio_model::{Point2, Profile, Segment, Turn};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const MIN_EXTENT: f64 = 0.05;
const MIN_OFFSET_DISTANCE: f64 = 1e-6;
const EARLY_STOP_TOL: f64 = 1e-8;
const OVERCONSTRAINED_TOL: f64 = 1e-3;
const PINNED_VERTEX_WEIGHT: f64 = 0.1;

/// Local closed-schema proxy for [`cadio_model::Point2`] without modifying `cadio-model`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Point2Schema {
    pub x: f64,
    pub y: f64,
}

/// Target arc for a [`ConstraintKind::Concentric`] constraint.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArcTarget {
    /// Another arc segment inside the active sketch (`arcs` segment index).
    SketchArc(usize),
    /// A projected 3D circular edge center on the sketch plane.
    ProjectedCircle {
        index: usize,
        #[schemars(with = "Point2Schema")]
        center: Point2,
    },
}

/// Supported lightweight 2D geometric and dimensional sketch constraints.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConstraintKind {
    Horizontal { segment: usize },
    Vertical { segment: usize },
    Equal { a: usize, b: usize },
    Concentric { a: usize, b: ArcTarget },
    Distance { a: usize, b: usize, value: f64 },
    Parallel { a: usize, b: usize },
    Perpendicular { a: usize, b: usize },
    Fixed { vertex: usize, x: f64, y: f64 },
    Tangent { line: usize, arc: usize },
    Radius { arc: usize, value: f64 },
}

/// A 2D sketch constraint attached to a sketch contour or persisted profile feature.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SketchConstraint {
    pub kind: ConstraintKind,
}

impl SketchConstraint {
    pub fn new(kind: ConstraintKind) -> Self {
        Self { kind }
    }

    /// Compact glyph text rendered on the canvas constraint badge.
    pub fn glyph_label(&self) -> String {
        match self.kind {
            ConstraintKind::Horizontal { .. } => "H".to_owned(),
            ConstraintKind::Vertical { .. } => "V".to_owned(),
            ConstraintKind::Equal { .. } => "=".to_owned(),
            ConstraintKind::Concentric { .. } => "◎".to_owned(),
            ConstraintKind::Distance { value, .. } => format!("{value:.1}"),
            ConstraintKind::Parallel { .. } => "∥".to_owned(),
            ConstraintKind::Perpendicular { .. } => "⊥".to_owned(),
            ConstraintKind::Fixed { .. } => "Fix".to_owned(),
            ConstraintKind::Tangent { .. } => "T".to_owned(),
            ConstraintKind::Radius { value, .. } => format!("R{value:.1}"),
        }
    }

    /// Anchor location in sketch plane `(u, v)` coordinates for placing the badge.
    pub fn anchor_point(&self, points: &[Point2], arcs: &[(usize, Point2)]) -> Option<Point2> {
        match self.kind {
            ConstraintKind::Horizontal { segment } | ConstraintKind::Vertical { segment } => {
                let (from, to) = segment_endpoints(segment, points, arcs)?;
                if !point_is_finite(from) || !point_is_finite(to) {
                    return None;
                }
                Some(from.midpoint(to))
            }
            ConstraintKind::Equal { a, .. } => {
                let (from, to) = segment_endpoints(a, points, arcs)?;
                if !point_is_finite(from) || !point_is_finite(to) {
                    return None;
                }
                if let Some((_, through)) = arcs.iter().find(|(after, _)| *after == a)
                    && point_is_finite(*through)
                {
                    return Some(*through);
                }
                Some(from.midpoint(to))
            }
            ConstraintKind::Concentric { a, b } => {
                if let Some((centre, _)) = arc_circle(a, points, arcs)
                    && point_is_finite(centre)
                {
                    return Some(centre);
                }
                match b {
                    ArcTarget::SketchArc(b_idx) => arc_circle(b_idx, points, arcs)
                        .map(|(centre, _)| centre)
                        .filter(|p| point_is_finite(*p)),
                    ArcTarget::ProjectedCircle { center, .. } => {
                        point_is_finite(center).then_some(center)
                    }
                }
            }
            ConstraintKind::Distance { a, b, .. } => {
                let pa = *points.get(a)?;
                let pb = *points.get(b)?;
                if !point_is_finite(pa) || !point_is_finite(pb) {
                    return None;
                }
                Some(pa.midpoint(pb))
            }
            ConstraintKind::Parallel { a, .. } => {
                let (from, to) = segment_endpoints(a, points, arcs)?;
                if !point_is_finite(from) || !point_is_finite(to) {
                    return None;
                }
                Some(from.midpoint(to))
            }
            ConstraintKind::Perpendicular { a, b } => {
                let (a0, a1) = segment_vertex_indices(a, points, arcs)?;
                let (b0, b1) = segment_vertex_indices(b, points, arcs)?;
                if let Some(shared) = [a0, a1].into_iter().find(|v| *v == b0 || *v == b1) {
                    let p = *points.get(shared)?;
                    return point_is_finite(p).then_some(p);
                }
                let (from, to) = (points[a0], points[a1]);
                if !point_is_finite(from) || !point_is_finite(to) {
                    return None;
                }
                Some(from.midpoint(to))
            }
            ConstraintKind::Fixed { vertex, .. } => {
                let p = *points.get(vertex)?;
                point_is_finite(p).then_some(p)
            }
            ConstraintKind::Tangent { line, arc } => {
                let (l0_idx, l1_idx) = segment_vertex_indices(line, points, arcs)?;
                let (a0_idx, a1_idx) = segment_vertex_indices(arc, points, arcs)?;
                if let Some(shared) = [l0_idx, l1_idx]
                    .into_iter()
                    .find(|v| *v == a0_idx || *v == a1_idx)
                {
                    let p = *points.get(shared)?;
                    return point_is_finite(p).then_some(p);
                }
                let (l0, l1) = (points[l0_idx], points[l1_idx]);
                if !point_is_finite(l0) || !point_is_finite(l1) {
                    return None;
                }
                if let Some((centre, _)) = arc_circle(arc, points, arcs)
                    && let Some(u) = normalized(sub(l1, l0))
                {
                    let proj = add(l0, scale(u, dot(sub(centre, l0), u)));
                    if point_is_finite(proj) {
                        return Some(proj);
                    }
                }
                Some(l0.midpoint(l1))
            }
            ConstraintKind::Radius { arc, .. } => {
                let (from, to) = segment_endpoints(arc, points, arcs)?;
                if !point_is_finite(from) || !point_is_finite(to) {
                    return None;
                }
                if let Some((_, through)) = arcs.iter().find(|(after, _)| *after == arc)
                    && point_is_finite(*through)
                {
                    return Some(*through);
                }
                None
            }
        }
    }
}

/// Solver outcome classifying remaining degrees of freedom vs. conflicts.
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConstraintStatus {
    UnderConstrained(usize),
    FullyConstrained,
    OverConstrained,
}

/// A closed sketch contour represented as ordered vertices and `(after_vertex, through)` arcs.
pub type ProfileLoop = (Vec<Point2>, Vec<(usize, Point2)>);

/// Result returned by [`solve_constraints`] and [`solve_constraints_with_options`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SolveReport {
    pub status: ConstraintStatus,
    pub dof: usize,
    pub rank: usize,
    pub residual: f64,
    pub iterations: usize,
    /// Indices of the constraints the kernel's minimal conflicting subset named, when the system
    /// is inconsistent. They index the constraint system the kernel built from this sketch's
    /// constraints in order, and are empty whenever the system is not inconsistent.
    pub conflicting_constraints: Vec<usize>,
}

/// Canonical snake_case status label for [`ConstraintStatus`].
pub fn constraint_status_label(status: ConstraintStatus) -> &'static str {
    match status {
        ConstraintStatus::UnderConstrained(_) => "under_constrained",
        ConstraintStatus::FullyConstrained => "well_constrained",
        ConstraintStatus::OverConstrained => "over_constrained",
    }
}

/// Canonical snake_case status label for [`cadio_kernel::constraint::ConstraintStatus`].
pub fn kernel_status_label(status: &KernelConstraintStatus) -> &'static str {
    match status {
        KernelConstraintStatus::WellConstrained => "well_constrained",
        KernelConstraintStatus::UnderConstrained { .. } => "under_constrained",
        KernelConstraintStatus::OverConstrained { .. } => "over_constrained",
        KernelConstraintStatus::Inconsistent { .. } => "inconsistent",
    }
}

fn clean_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

fn point_is_finite(point: Point2) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

fn sub(a: Point2, b: Point2) -> Point2 {
    Point2::new(a.x - b.x, a.y - b.y)
}

fn add(a: Point2, b: Point2) -> Point2 {
    Point2::new(a.x + b.x, a.y + b.y)
}

fn scale(p: Point2, s: f64) -> Point2 {
    Point2::new(p.x * s, p.y * s)
}

fn dot(a: Point2, b: Point2) -> f64 {
    a.x * b.x + a.y * b.y
}

fn cross(a: Point2, b: Point2) -> f64 {
    a.x * b.y - a.y * b.x
}

fn norm(p: Point2) -> f64 {
    p.x.hypot(p.y)
}

fn normalized(p: Point2) -> Option<Point2> {
    let len = norm(p);
    if !len.is_finite() || len <= 1e-12 {
        None
    } else {
        Some(scale(p, 1.0 / len))
    }
}

fn left_normal(unit: Point2) -> Point2 {
    Point2::new(-unit.y, unit.x)
}

fn right_normal(unit: Point2) -> Point2 {
    Point2::new(unit.y, -unit.x)
}

fn arc_sweep(centre: Point2, from: Point2, to: Point2, turn: Turn) -> f64 {
    let a0 = (from.y - centre.y).atan2(from.x - centre.x);
    let a1 = (to.y - centre.y).atan2(to.x - centre.x);
    let mut sweep = a1 - a0;
    match turn {
        Turn::Ccw => {
            while sweep <= 0.0 {
                sweep += std::f64::consts::TAU;
            }
        }
        Turn::Cw => {
            while sweep >= 0.0 {
                sweep -= std::f64::consts::TAU;
            }
        }
    }
    sweep
}

fn arc_through_midpoint(
    centre: Point2,
    radius: f64,
    from: Point2,
    to: Point2,
    turn: Turn,
) -> Point2 {
    let a0 = (from.y - centre.y).atan2(from.x - centre.x);
    let sweep = arc_sweep(centre, from, to, turn);
    let a_mid = a0 + 0.5 * sweep;
    Point2::new(
        clean_zero(centre.x + radius * a_mid.cos()),
        clean_zero(centre.y + radius * a_mid.sin()),
    )
}

fn segment_count(points: &[Point2], arcs: &[(usize, Point2)]) -> usize {
    if points.len() < 2 {
        0
    } else if points.len() == 2 && arcs.is_empty() {
        1
    } else {
        points.len()
    }
}

fn segment_vertex_indices(
    segment: usize,
    points: &[Point2],
    arcs: &[(usize, Point2)],
) -> Option<(usize, usize)> {
    let count = segment_count(points, arcs);
    if segment >= count {
        return None;
    }
    Some((segment, (segment + 1) % points.len()))
}

fn segment_endpoints(
    segment: usize,
    points: &[Point2],
    arcs: &[(usize, Point2)],
) -> Option<(Point2, Point2)> {
    let (i, j) = segment_vertex_indices(segment, points, arcs)?;
    Some((points[i], points[j]))
}

fn is_arc_segment(segment: usize, arcs: &[(usize, Point2)]) -> bool {
    arcs.iter().any(|(after, _)| *after == segment)
}

fn arc_circle(
    segment: usize,
    points: &[Point2],
    arcs: &[(usize, Point2)],
) -> Option<(Point2, f64)> {
    let (from, to) = segment_endpoints(segment, points, arcs)?;
    let through = arcs.iter().find(|(after, _)| *after == segment)?.1;
    if !point_is_finite(from) || !point_is_finite(through) || !point_is_finite(to) {
        return None;
    }
    match Segment::arc_through(from, through, to).ok()? {
        Segment::Arc { centre, radius, .. } => Some((centre, radius)),
        Segment::Line { .. } => None,
    }
}

fn point_to_line_signed_clearance(
    arc: usize,
    line: usize,
    points: &[Point2],
    arcs: &[(usize, Point2)],
) -> Option<f64> {
    let (l0, l1) = segment_endpoints(line, points, arcs)?;
    if !point_is_finite(l0) || !point_is_finite(l1) {
        return None;
    }
    let dir = normalized(sub(l1, l0))?;
    let (centre, radius) = arc_circle(arc, points, arcs)?;
    let dist = cross(sub(centre, l0), dir).abs();
    let f = dist - radius;
    f.is_finite().then_some(f)
}

fn segments_from_loop(points: &[Point2], arcs: &[(usize, Point2)]) -> Result<Vec<Segment>, String> {
    let count = points.len();
    if count < 2 {
        return Err("a closed profile needs at least two vertices".to_owned());
    }
    for (idx, pt) in points.iter().enumerate() {
        if !point_is_finite(*pt) {
            return Err(format!("vertex {idx} has non-finite coordinates"));
        }
    }
    let mut seen_arcs = Vec::with_capacity(arcs.len());
    for &(after, through) in arcs {
        if after >= count {
            return Err(format!(
                "an arc starts at point {after}, and the outline has {count} points"
            ));
        }
        if !point_is_finite(through) {
            return Err(format!("arc {after} has non-finite through point"));
        }
        if seen_arcs.contains(&after) {
            return Err(format!("duplicate arc on segment {after}"));
        }
        seen_arcs.push(after);
    }
    let mut segments = Vec::with_capacity(count);
    for index in 0..count {
        let from = points[index];
        let to = points[(index + 1) % count];
        let through = arcs
            .iter()
            .find(|(after, _)| *after == index)
            .map(|(_, pt)| *pt);
        let segment = match through {
            Some(pt) => Segment::arc_through(from, pt, to).map_err(|e| e.words().to_owned())?,
            None => Segment::Line { from, to },
        };
        segments.push(segment);
    }
    Ok(segments)
}

/// Generate a CCW 4-corner rectangle centered at `center` with half-extents `(half_w, half_h)`.
pub fn center_rect_points(center: Point2, half_w: f64, half_h: f64) -> Result<Vec<Point2>, String> {
    if !point_is_finite(center)
        || !half_w.is_finite()
        || !half_h.is_finite()
        || half_w < MIN_EXTENT
        || half_h < MIN_EXTENT
    {
        return Err(
            "center rectangle needs finite coordinates and half-extents of at least 0.05"
                .to_owned(),
        );
    }
    Ok(vec![
        Point2::new(clean_zero(center.x - half_w), clean_zero(center.y - half_h)),
        Point2::new(clean_zero(center.x + half_w), clean_zero(center.y - half_h)),
        Point2::new(clean_zero(center.x + half_w), clean_zero(center.y + half_h)),
        Point2::new(clean_zero(center.x - half_w), clean_zero(center.y + half_h)),
    ])
}

/// Generate a stadium slot loop (4 CCW points + 2 semicircle arcs matching
/// `cadio_model::Profile::slot` topology) and validate it with `Profile::check()`.
pub fn slot_profile(a: Point2, b: Point2, radius: f64) -> Result<ProfileLoop, String> {
    if !point_is_finite(a) || !point_is_finite(b) {
        return Err("slot centerline endpoints must be finite".to_owned());
    }
    if !radius.is_finite() || radius < MIN_EXTENT {
        return Err("slot radius must be finite and at least 0.05".to_owned());
    }
    let delta = sub(b, a);
    let length = norm(delta);
    if !length.is_finite() || length < MIN_EXTENT {
        return Err("slot centerline length must be at least 0.05".to_owned());
    }
    let u = scale(delta, 1.0 / length);
    let n = left_normal(u);
    let offset_n = scale(n, radius);
    let offset_u = scale(u, radius);
    let clean_pt = |p: Point2| Point2::new(clean_zero(p.x), clean_zero(p.y));
    let points = vec![
        clean_pt(sub(a, offset_n)),
        clean_pt(sub(b, offset_n)),
        clean_pt(add(b, offset_n)),
        clean_pt(add(a, offset_n)),
    ];
    let arcs = vec![
        (1, clean_pt(add(b, offset_u))),
        (3, clean_pt(sub(a, offset_u))),
    ];
    let segments = segments_from_loop(&points, &arcs)?;
    Profile::from_segments(segments)
        .check()
        .map_err(|e| e.words().to_owned())?;
    Ok((points, arcs))
}

#[derive(Clone, Copy)]
struct OffsetLine {
    origin: Point2,
    dir: Point2,
    outward_normal: Point2,
}

#[derive(Clone, Copy)]
struct OffsetArc {
    centre: Point2,
    orig_radius: f64,
    next_radius: f64,
    turn: Turn,
    orig_from: Point2,
    orig_to: Point2,
}

#[derive(Clone, Copy)]
enum OffsetPrimitive {
    Line(OffsetLine),
    Arc(OffsetArc),
}

impl OffsetPrimitive {
    fn outward_normal_at(&self, vertex: Point2) -> Option<Point2> {
        match *self {
            Self::Line(line) => Some(line.outward_normal),
            Self::Arc(arc) => {
                let radial = normalized(sub(vertex, arc.centre))?;
                Some(match arc.turn {
                    Turn::Ccw => radial,
                    Turn::Cw => scale(radial, -1.0),
                })
            }
        }
    }
}

fn normalize_ccw_loop(points: &[Point2], arcs: &[(usize, Point2)]) -> Result<ProfileLoop, String> {
    if points.len() < 3 && arcs.len() < 2 {
        return Err("parallel offset requires a closed loop".to_owned());
    }
    let segments = segments_from_loop(points, arcs)?;
    let profile = Profile::from_segments(segments);
    let area = profile.signed_area();
    if !area.is_finite() || area.abs() <= 1e-12 {
        return Err("the profile bounds no area".to_owned());
    }
    if area > 0.0 {
        profile.check().map_err(|e| e.words().to_owned())?;
        return Ok((points.to_vec(), arcs.to_vec()));
    }
    let n = points.len();
    let mut rev_points = points.to_vec();
    rev_points.reverse();
    let rev_arcs: Vec<(usize, Point2)> = arcs
        .iter()
        .map(|&(after, through)| ((2 * n - 2 - after) % n, through))
        .collect();
    let rev_segments = segments_from_loop(&rev_points, &rev_arcs)?;
    Profile::from_segments(rev_segments)
        .check()
        .map_err(|e| e.words().to_owned())?;
    Ok((rev_points, rev_arcs))
}

fn build_offset_primitive(segment: &Segment, distance: f64) -> Result<OffsetPrimitive, String> {
    match *segment {
        Segment::Line { from, to } => {
            let dir = normalized(sub(to, from))
                .ok_or_else(|| "the profile has a segment of zero length".to_owned())?;
            let outward_normal = right_normal(dir);
            let origin = add(from, scale(outward_normal, distance));
            Ok(OffsetPrimitive::Line(OffsetLine {
                origin,
                dir,
                outward_normal,
            }))
        }
        Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } => {
            let next_radius = match turn {
                Turn::Ccw => radius + distance,
                Turn::Cw => radius - distance,
            };
            if !next_radius.is_finite() || next_radius < MIN_EXTENT {
                return Err(format!(
                    "offset radius {next_radius:.3} is below minimum {MIN_EXTENT}"
                ));
            }
            Ok(OffsetPrimitive::Arc(OffsetArc {
                centre,
                orig_radius: radius,
                next_radius,
                turn,
                orig_from: from,
                orig_to: to,
            }))
        }
    }
}

fn intersect_offset_lines(
    a: OffsetLine,
    b: OffsetLine,
    orig_vertex: Point2,
    distance: f64,
) -> Result<Point2, String> {
    let denom = cross(a.dir, b.dir);
    if denom.abs() <= 1e-9 {
        if dot(a.dir, b.dir) > 0.0 {
            return Ok(add(orig_vertex, scale(a.outward_normal, distance)));
        }
        return Err("cannot offset degenerate parallel reversal at corner".to_owned());
    }
    let delta = sub(b.origin, a.origin);
    let t = cross(delta, b.dir) / denom;
    let candidate = add(a.origin, scale(a.dir, t));
    if !point_is_finite(candidate) {
        return Err("offset corner produced non-finite coordinates".to_owned());
    }
    Ok(candidate)
}

fn corner_reference_point(
    prev: &OffsetPrimitive,
    next: &OffsetPrimitive,
    orig_vertex: Point2,
    distance: f64,
) -> Point2 {
    let n0 = prev
        .outward_normal_at(orig_vertex)
        .unwrap_or(Point2::new(0.0, 0.0));
    let n1 = next
        .outward_normal_at(orig_vertex)
        .unwrap_or(Point2::new(0.0, 0.0));
    let avg = normalized(add(n0, n1)).unwrap_or(n0);
    add(orig_vertex, scale(avg, distance))
}

fn intersect_offset_line_arc(
    line: OffsetLine,
    arc: OffsetArc,
    orig_vertex: Point2,
    ref_point: Point2,
) -> Result<Point2, String> {
    // Preserve exact tangency when the straight segment and arc share the same outward radial
    // normal at `orig_vertex`, avoiding quadratic rounding near zero discriminant.
    if let Some(radial) = normalized(sub(orig_vertex, arc.centre)) {
        let arc_out = match arc.turn {
            Turn::Ccw => radial,
            Turn::Cw => scale(radial, -1.0),
        };
        if dot(line.outward_normal, arc_out) >= 1.0 - 1e-6 {
            return Ok(add(arc.centre, scale(radial, arc.next_radius)));
        }
    }
    let f = sub(line.origin, arc.centre);
    let b = dot(f, line.dir);
    let c = dot(f, f) - arc.next_radius * arc.next_radius;
    let disc = b * b - c;
    if disc < -1e-7 {
        return Err("offset line and adjacent arc no longer meet".to_owned());
    }
    let root = disc.max(0.0).sqrt();
    let p1 = add(line.origin, scale(line.dir, -b - root));
    let p2 = add(line.origin, scale(line.dir, -b + root));
    if p1.distance(ref_point) <= p2.distance(ref_point) {
        Ok(p1)
    } else {
        Ok(p2)
    }
}

fn intersect_offset_arcs(
    a: OffsetArc,
    b: OffsetArc,
    orig_vertex: Point2,
    ref_point: Point2,
) -> Result<Point2, String> {
    let delta = sub(b.centre, a.centre);
    let d = norm(delta);
    if d <= 1e-6 && a.turn == b.turn && (a.next_radius - b.next_radius).abs() <= 1e-6 {
        let radial = normalized(sub(orig_vertex, a.centre))
            .ok_or_else(|| "degenerate concentric arc vertex".to_owned())?;
        return Ok(add(a.centre, scale(radial, a.next_radius)));
    }
    if d <= 1e-9
        || d > a.next_radius + b.next_radius + 1e-7
        || d < (a.next_radius - b.next_radius).abs() - 1e-7
    {
        return Err("offset arcs no longer meet".to_owned());
    }
    let along = (a.next_radius * a.next_radius - b.next_radius * b.next_radius + d * d) / (2.0 * d);
    let h_sq = (a.next_radius * a.next_radius - along * along).max(0.0);
    let base = add(a.centre, scale(delta, along / d));
    let h = h_sq.sqrt();
    let perp = Point2::new(-delta.y * h / d, delta.x * h / d);
    let p1 = add(base, perp);
    let p2 = sub(base, perp);
    if p1.distance(ref_point) <= p2.distance(ref_point) {
        Ok(p1)
    } else {
        Ok(p2)
    }
}

fn intersect_offset_pair(
    prev: &OffsetPrimitive,
    next: &OffsetPrimitive,
    orig_vertex: Point2,
    distance: f64,
) -> Result<Point2, String> {
    let ref_point = corner_reference_point(prev, next, orig_vertex, distance);
    let pt = match (*prev, *next) {
        (OffsetPrimitive::Line(a), OffsetPrimitive::Line(b)) => {
            intersect_offset_lines(a, b, orig_vertex, distance)?
        }
        (OffsetPrimitive::Line(line), OffsetPrimitive::Arc(arc))
        | (OffsetPrimitive::Arc(arc), OffsetPrimitive::Line(line)) => {
            intersect_offset_line_arc(line, arc, orig_vertex, ref_point)?
        }
        (OffsetPrimitive::Arc(a), OffsetPrimitive::Arc(b)) => {
            intersect_offset_arcs(a, b, orig_vertex, ref_point)?
        }
    };
    Ok(Point2::new(clean_zero(pt.x), clean_zero(pt.y)))
}

/// Signed outward (`distance > 0`) or inward (`distance < 0`) parallel offset for a
/// closed loop of straight segments and circular arcs, preserving polygon / circle / slot
/// topology and validating the result via [`Profile::check`].
pub fn offset_profile_loop(
    points: &[Point2],
    arcs: &[(usize, Point2)],
    distance: f64,
) -> Result<ProfileLoop, String> {
    if !distance.is_finite() || distance.abs() < MIN_OFFSET_DISTANCE {
        return Err("offset distance must be finite and non-zero".to_owned());
    }
    let (ccw_points, ccw_arcs) = normalize_ccw_loop(points, arcs)?;
    let ccw_segments = segments_from_loop(&ccw_points, &ccw_arcs)?;
    let primitives: Vec<OffsetPrimitive> = ccw_segments
        .iter()
        .map(|seg| build_offset_primitive(seg, distance))
        .collect::<Result<Vec<_>, _>>()?;

    let n = ccw_points.len();
    let mut out_points = Vec::with_capacity(n);
    for i in 0..n {
        let prev = &primitives[(i + n - 1) % n];
        let next = &primitives[i];
        out_points.push(intersect_offset_pair(prev, next, ccw_points[i], distance)?);
    }

    let mut out_arcs = Vec::with_capacity(ccw_arcs.len());
    for (i, prim) in primitives.iter().enumerate() {
        let from_new = out_points[i];
        let to_new = out_points[(i + 1) % n];
        match *prim {
            OffsetPrimitive::Line(line) => {
                // Guard against inward offsets that flip every edge 180° (e.g. a square
                // offset past its center turns back into a CCW square of inverted edges).
                if dot(sub(to_new, from_new), line.dir) <= 1e-9 {
                    return Err("offset collapsed or inverted a straight segment".to_owned());
                }
            }
            OffsetPrimitive::Arc(arc) => {
                let sweep = arc_sweep(arc.centre, from_new, to_new, arc.turn);
                if !sweep.is_finite()
                    || sweep.abs() <= 1e-6
                    || sweep.abs() > std::f64::consts::PI + 1e-6
                {
                    return Err("offset arc sweep is collapsed or exceeds half turn".to_owned());
                }
                let orig_sweep = arc_sweep(arc.centre, arc.orig_from, arc.orig_to, arc.turn);
                if arc.orig_radius <= 0.0 || orig_sweep.abs() <= 1e-6 {
                    return Err("degenerate source arc in offset".to_owned());
                }
                let through_new =
                    arc_through_midpoint(arc.centre, arc.next_radius, from_new, to_new, arc.turn);
                out_arcs.push((i, through_new));
            }
        }
    }

    let out_segments = segments_from_loop(&out_points, &out_arcs)?;
    Profile::from_segments(out_segments)
        .check()
        .map_err(|e| e.words().to_owned())?;
    Ok((out_points, out_arcs))
}

/// Validate a constraint against active sketch geometry and live `projected_circles`.
pub fn validate_constraint(
    kind: ConstraintKind,
    points: &[Point2],
    arcs: &[(usize, Point2)],
    projected_circles: &[Point2],
) -> Result<(), String> {
    validate_constraint_with_projected(kind, points, arcs, Some(projected_circles))
}

/// Validate a persisted constraint on a `doc.create_profile` feature where transient
/// UI `projected_circles` are not mounted.
pub fn validate_persisted_constraint(
    kind: ConstraintKind,
    points: &[Point2],
    arcs: &[(usize, Point2)],
) -> Result<(), String> {
    validate_constraint_with_projected(kind, points, arcs, None)
}

fn validate_constraint_with_projected(
    kind: ConstraintKind,
    points: &[Point2],
    arcs: &[(usize, Point2)],
    projected_circles: Option<&[Point2]>,
) -> Result<(), String> {
    let count = segment_count(points, arcs);
    match kind {
        ConstraintKind::Horizontal { segment } | ConstraintKind::Vertical { segment } => {
            if segment >= count {
                return Err(format!(
                    "segment index {segment} is out of bounds for {count} segments"
                ));
            }
            let (from, to) = segment_endpoints(segment, points, arcs)
                .ok_or_else(|| format!("segment {segment} has no valid endpoints"))?;
            if !point_is_finite(from) || !point_is_finite(to) {
                return Err(format!("segment {segment} has non-finite endpoints"));
            }
            Ok(())
        }
        ConstraintKind::Equal { a, b } => {
            if a >= count || b >= count {
                return Err(format!(
                    "segment index out of bounds for Equal ({a}, {b} in {count} segments)"
                ));
            }
            if a == b {
                return Err(format!(
                    "Equal constraint requires two distinct segments (got {a} == {b})"
                ));
            }
            let a_is_arc = is_arc_segment(a, arcs);
            let b_is_arc = is_arc_segment(b, arcs);
            if a_is_arc != b_is_arc {
                return Err(
                    "Equal constraint cannot mix a straight segment and an arc segment".to_owned(),
                );
            }
            if a_is_arc
                && (arc_circle(a, points, arcs).is_none() || arc_circle(b, points, arcs).is_none())
            {
                return Err("Equal arc constraint requires valid non-collinear arcs".to_owned());
            }
            Ok(())
        }
        ConstraintKind::Concentric { a, b } => {
            if a >= count {
                return Err(format!(
                    "arc segment index {a} is out of bounds for {count} segments"
                ));
            }
            if !is_arc_segment(a, arcs) {
                return Err(format!(
                    "Concentric constraint requires an arc segment, but segment {a} is straight"
                ));
            }
            if arc_circle(a, points, arcs).is_none() {
                return Err(format!("arc segment {a} is collinear and has no center"));
            }
            match b {
                ArcTarget::SketchArc(b_idx) => {
                    if b_idx >= count {
                        return Err(format!(
                            "target arc segment index {b_idx} is out of bounds for {count} segments"
                        ));
                    }
                    if a == b_idx {
                        return Err(format!(
                            "Concentric constraint requires two distinct arcs (got {a} == {b_idx})"
                        ));
                    }
                    if !is_arc_segment(b_idx, arcs) {
                        return Err(format!(
                            "Concentric constraint requires a target arc segment, but segment {b_idx} is straight"
                        ));
                    }
                    if arc_circle(b_idx, points, arcs).is_none() {
                        return Err(format!(
                            "arc segment {b_idx} is collinear and has no center"
                        ));
                    }
                }
                ArcTarget::ProjectedCircle { index, center } => {
                    if !point_is_finite(center) {
                        return Err("projected circle center must be finite".to_owned());
                    }
                    if let Some(projected) = projected_circles {
                        let Some(&proj_center) = projected.get(index) else {
                            return Err(format!(
                                "projected circle index {index} is out of bounds ({} projected circles)",
                                projected.len()
                            ));
                        };
                        if !point_is_finite(proj_center) {
                            return Err("projected circle center must be finite".to_owned());
                        }
                    }
                }
            }
            Ok(())
        }
        ConstraintKind::Distance { a, b, value } => {
            if !value.is_finite() || value <= 0.0 {
                return Err(format!(
                    "Distance constraint value must be finite and > 0.0 (got {value})"
                ));
            }
            if a >= points.len() || b >= points.len() {
                return Err(format!(
                    "vertex index out of bounds for Distance ({a}, {b} in {} points)",
                    points.len()
                ));
            }
            if a == b {
                return Err(format!(
                    "Distance constraint requires two distinct vertices (got {a} == {b})"
                ));
            }
            if !point_is_finite(points[a]) || !point_is_finite(points[b]) {
                return Err("Distance constraint endpoints must be finite".to_owned());
            }
            Ok(())
        }
        ConstraintKind::Parallel { a, b } | ConstraintKind::Perpendicular { a, b } => {
            let label = if matches!(kind, ConstraintKind::Parallel { .. }) {
                "Parallel"
            } else {
                "Perpendicular"
            };
            if a >= count || b >= count {
                return Err(format!(
                    "segment index out of bounds for {label} ({a}, {b} in {count} segments)"
                ));
            }
            if a == b {
                return Err(format!(
                    "{label} constraint requires two distinct segments (got {a} == {b})"
                ));
            }
            if is_arc_segment(a, arcs) || is_arc_segment(b, arcs) {
                return Err(format!("{label} constraint requires two straight segments"));
            }
            let (a0, a1) = segment_endpoints(a, points, arcs)
                .ok_or_else(|| format!("segment {a} has no valid endpoints"))?;
            let (b0, b1) = segment_endpoints(b, points, arcs)
                .ok_or_else(|| format!("segment {b} has no valid endpoints"))?;
            if !point_is_finite(a0)
                || !point_is_finite(a1)
                || !point_is_finite(b0)
                || !point_is_finite(b1)
            {
                return Err(format!("{label} constraint endpoints must be finite"));
            }
            Ok(())
        }
        ConstraintKind::Fixed { vertex, x, y } => {
            if vertex >= points.len() {
                return Err(format!(
                    "vertex index {vertex} is out of bounds for {} points",
                    points.len()
                ));
            }
            if !x.is_finite() || !y.is_finite() || !point_is_finite(points[vertex]) {
                return Err("Fixed constraint coordinates must be finite".to_owned());
            }
            Ok(())
        }
        ConstraintKind::Tangent { line, arc } => {
            if line >= count || arc >= count {
                return Err(format!(
                    "segment index out of bounds for Tangent (line={line}, arc={arc} in {count} segments)"
                ));
            }
            if line == arc {
                return Err(format!(
                    "Tangent constraint requires a distinct line and arc (got {line} == {arc})"
                ));
            }
            if is_arc_segment(line, arcs) {
                return Err(format!(
                    "Tangent constraint requires a straight `line`, but segment {line} is an arc"
                ));
            }
            if !is_arc_segment(arc, arcs) {
                return Err(format!(
                    "Tangent constraint requires an `arc` segment, but segment {arc} is straight"
                ));
            }
            let (l0, l1) = segment_endpoints(line, points, arcs)
                .ok_or_else(|| format!("line segment {line} has no valid endpoints"))?;
            if !point_is_finite(l0) || !point_is_finite(l1) || l0.distance(l1) <= 1e-12 {
                return Err(format!(
                    "Tangent line segment {line} must have finite, non-degenerate endpoints"
                ));
            }
            if arc_circle(arc, points, arcs).is_none() {
                return Err(format!(
                    "Tangent arc segment {arc} is collinear and has no circle"
                ));
            }
            Ok(())
        }
        ConstraintKind::Radius { arc, value } => {
            if !value.is_finite() || value <= 0.0 {
                return Err(format!(
                    "Radius constraint value must be finite and > 0.0 (got {value})"
                ));
            }
            if arc >= count {
                return Err(format!(
                    "arc segment index {arc} is out of bounds for {count} segments"
                ));
            }
            if !is_arc_segment(arc, arcs) {
                return Err(format!(
                    "Radius constraint requires an arc segment, but segment {arc} is straight"
                ));
            }
            if arc_circle(arc, points, arcs).is_none() {
                return Err(format!("arc segment {arc} is collinear and has no circle"));
            }
            Ok(())
        }
    }
}

/// Similarity-preserving local chord coordinates for an arc's `through` point,
/// so moving either endpoint keeps the arc's bulge and non-collinearity intact.
#[derive(Clone, Copy)]
struct ArcChordFrame {
    arc_pos: usize,
    seg_idx: usize,
    from_idx: usize,
    to_idx: usize,
    t_coeff: f64,
    n_coeff: f64,
    degenerate: bool,
    old_from: Point2,
    old_to: Point2,
}

fn snapshot_arc_frames(points: &[Point2], arcs: &[(usize, Point2)]) -> Vec<ArcChordFrame> {
    let mut frames = Vec::with_capacity(arcs.len());
    for (arc_pos, &(seg_idx, through)) in arcs.iter().enumerate() {
        let Some((from_idx, to_idx)) = segment_vertex_indices(seg_idx, points, arcs) else {
            continue;
        };
        let from = points[from_idx];
        let to = points[to_idx];
        let chord = sub(to, from);
        let half_len = 0.5 * norm(chord);
        if let Some(u) = normalized(chord)
            && half_len > 1e-12
        {
            let mid = from.midpoint(to);
            let rel = sub(through, mid);
            let n = left_normal(u);
            frames.push(ArcChordFrame {
                arc_pos,
                seg_idx,
                from_idx,
                to_idx,
                t_coeff: dot(rel, u) / half_len,
                n_coeff: dot(rel, n) / half_len,
                degenerate: false,
                old_from: from,
                old_to: to,
            });
        } else {
            frames.push(ArcChordFrame {
                arc_pos,
                seg_idx,
                from_idx,
                to_idx,
                t_coeff: 0.0,
                n_coeff: 0.0,
                degenerate: true,
                old_from: from,
                old_to: to,
            });
        }
    }
    frames
}

fn refresh_other_arcs(
    points: &[Point2],
    arcs: &mut [(usize, Point2)],
    frames: &[ArcChordFrame],
    skip_seg_a: Option<usize>,
    skip_seg_b: Option<usize>,
) {
    for frame in frames {
        if Some(frame.seg_idx) == skip_seg_a || Some(frame.seg_idx) == skip_seg_b {
            continue;
        }
        let from = points[frame.from_idx];
        let to = points[frame.to_idx];
        if from == frame.old_from && to == frame.old_to {
            continue;
        }
        if frame.degenerate {
            let avg_dp = scale(add(sub(from, frame.old_from), sub(to, frame.old_to)), 0.5);
            arcs[frame.arc_pos].1 = add(arcs[frame.arc_pos].1, avg_dp);
            continue;
        }
        let chord = sub(to, from);
        let half_len = 0.5 * norm(chord);
        if let Some(u) = normalized(chord)
            && half_len > 1e-12
        {
            let mid = from.midpoint(to);
            let n = left_normal(u);
            let rel = scale(
                add(scale(u, frame.t_coeff), scale(n, frame.n_coeff)),
                half_len,
            );
            arcs[frame.arc_pos].1 = add(mid, rel);
        }
    }
}

fn project_axis_alignment(
    i: usize,
    j: usize,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
    horizontal: bool,
) {
    let wi = weights[i];
    let wj = weights[j];
    let w_sum = wi + wj;
    if w_sum <= 0.0 {
        return;
    }
    let frames = snapshot_arc_frames(points, arcs);
    if horizontal {
        let dy = points[j].y - points[i].y;
        points[i].y += dy * (wi / w_sum);
        points[j].y -= dy * (wj / w_sum);
    } else {
        let dx = points[j].x - points[i].x;
        points[i].x += dx * (wi / w_sum);
        points[j].x -= dx * (wj / w_sum);
    }
    refresh_other_arcs(points, arcs, &frames, None, None);
}

fn project_distance_pair(i: usize, j: usize, target: f64, points: &mut [Point2], weights: &[f64]) {
    let wi = weights[i];
    let wj = weights[j];
    let w_sum = wi + wj;
    if w_sum <= 0.0 {
        return;
    }
    let delta = sub(points[j], points[i]);
    let dist = norm(delta);
    let dir = if dist > 1e-12 {
        scale(delta, 1.0 / dist)
    } else {
        Point2::new(1.0, 0.0)
    };
    let err = dist - target;
    points[i] = add(points[i], scale(dir, err * (wi / w_sum)));
    points[j] = sub(points[j], scale(dir, err * (wj / w_sum)));
}

fn project_equal_lines(
    a: usize,
    b: usize,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    let (Some((a0, a1)), Some((b0, b1))) = (
        segment_vertex_indices(a, points, arcs),
        segment_vertex_indices(b, points, arcs),
    ) else {
        return;
    };
    let wa = weights[a0] + weights[a1];
    let wb = weights[b0] + weights[b1];
    let w_total = wa + wb;
    if w_total <= 0.0 {
        return;
    }
    let len_a = points[a0].distance(points[a1]);
    let len_b = points[b0].distance(points[b1]);
    let target = (wb * len_a + wa * len_b) / w_total;
    let frames = snapshot_arc_frames(points, arcs);
    if wa > 0.0 {
        project_distance_pair(a0, a1, target, points, weights);
    }
    if wb > 0.0 {
        project_distance_pair(b0, b1, target, points, weights);
    }
    refresh_other_arcs(points, arcs, &frames, None, None);
}

fn rotate_segment_about_centroid(
    i: usize,
    j: usize,
    target_dir: Point2,
    len: f64,
    points: &mut [Point2],
    weights: &[f64],
) {
    let wi = weights[i];
    let wj = weights[j];
    let w_sum = wi + wj;
    if w_sum <= 0.0 || !len.is_finite() || len <= 1e-12 {
        return;
    }
    let pivot = add(scale(points[i], wj / w_sum), scale(points[j], wi / w_sum));
    points[i] = sub(pivot, scale(target_dir, len * (wi / w_sum)));
    points[j] = add(pivot, scale(target_dir, len * (wj / w_sum)));
}

fn project_parallel_or_perpendicular(
    a: usize,
    b: usize,
    perpendicular: bool,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    if a == b || is_arc_segment(a, arcs) || is_arc_segment(b, arcs) {
        return;
    }
    let (Some((a0, a1)), Some((b0, b1))) = (
        segment_vertex_indices(a, points, arcs),
        segment_vertex_indices(b, points, arcs),
    ) else {
        return;
    };
    let da = sub(points[a1], points[a0]);
    let db = sub(points[b1], points[b0]);
    let la = norm(da);
    let lb = norm(db);
    let (Some(ua), Some(ub)) = (normalized(da), normalized(db)) else {
        return;
    };
    let wa = weights[a0] + weights[a1];
    let wb = weights[b0] + weights[b1];
    if wa + wb <= 0.0 {
        return;
    }

    let (u_target_a, u_target_b) = if perpendicular {
        let left = left_normal(ub);
        let right = right_normal(ub);
        let ub_perp = if dot(ua, left) >= 0.0 { left } else { right };
        let Some(u_a) = normalized(add(scale(ua, wb), scale(ub_perp, wa))) else {
            return;
        };
        let n1 = left_normal(u_a);
        let n2 = right_normal(u_a);
        let u_b = if dot(ub, n1) >= 0.0 { n1 } else { n2 };
        (u_a, u_b)
    } else {
        let same_sign = dot(ua, ub) >= 0.0;
        let ub_signed = if same_sign { ub } else { scale(ub, -1.0) };
        let Some(u_a) = normalized(add(scale(ua, wb), scale(ub_signed, wa))) else {
            return;
        };
        let u_b = if same_sign { u_a } else { scale(u_a, -1.0) };
        (u_a, u_b)
    };

    let frames = snapshot_arc_frames(points, arcs);
    if wa > 0.0 {
        rotate_segment_about_centroid(a0, a1, u_target_a, la, points, weights);
    }
    if wb > 0.0 {
        rotate_segment_about_centroid(b0, b1, u_target_b, lb, points, weights);
    }
    refresh_other_arcs(points, arcs, &frames, None, None);
}

fn project_tangent(
    line: usize,
    arc: usize,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    if line == arc || is_arc_segment(line, arcs) || !is_arc_segment(arc, arcs) {
        return;
    }
    let (Some((l0_idx, l1_idx)), Some((a0_idx, a1_idx))) = (
        segment_vertex_indices(line, points, arcs),
        segment_vertex_indices(arc, points, arcs),
    ) else {
        return;
    };
    let Some(f) = point_to_line_signed_clearance(arc, line, points, arcs) else {
        return;
    };
    if f.abs() <= EARLY_STOP_TOL {
        return;
    }
    let mut verts = Vec::with_capacity(4);
    for v in [l0_idx, l1_idx, a0_idx, a1_idx] {
        if !verts.contains(&v) {
            verts.push(v);
        }
    }
    let grad_rows = central_diff_arc_rows(
        points,
        &verts,
        |pts| Some(vec![point_to_line_signed_clearance(arc, line, pts, arcs)?]),
        1,
    );
    let grad = &grad_rows[0];
    let mut denom = 0.0;
    for &v in &verts {
        let gx = grad[2 * v];
        let gy = grad[2 * v + 1];
        if !gx.is_finite() || !gy.is_finite() {
            return;
        }
        denom += weights[v] * (gx * gx + gy * gy);
    }
    if !denom.is_finite() || denom <= 1e-18 {
        return;
    }

    let frames = snapshot_arc_frames(points, arcs);
    let base_points = points.to_vec();
    let mut alpha = 1.0;
    let mut accepted = false;
    for _ in 0..8 {
        let mut candidate = base_points.clone();
        let mut ok = true;
        for &v in &verts {
            let step = alpha * weights[v] * (f / denom);
            candidate[v].x -= step * grad[2 * v];
            candidate[v].y -= step * grad[2 * v + 1];
            if !point_is_finite(candidate[v]) {
                ok = false;
                break;
            }
        }
        if ok
            && candidate[l0_idx].distance(candidate[l1_idx]) > 1e-12
            && arc_circle(arc, &candidate, arcs).is_some()
        {
            points.copy_from_slice(&candidate);
            accepted = true;
            break;
        }
        alpha *= 0.5;
    }
    if accepted {
        refresh_other_arcs(points, arcs, &frames, Some(arc), None);
    }
}

fn scale_single_arc_to_radius(
    seg_idx: usize,
    target_radius: f64,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    let Some((i, j)) = segment_vertex_indices(seg_idx, points, arcs) else {
        return;
    };
    let Some(arc_pos) = arcs.iter().position(|(after, _)| *after == seg_idx) else {
        return;
    };
    let Some((centre, radius)) = arc_circle(seg_idx, points, arcs) else {
        return;
    };
    if radius <= 1e-12 || !target_radius.is_finite() || target_radius <= 0.0 {
        return;
    }
    let factor = target_radius / radius;
    let wi = weights[i];
    let wj = weights[j];
    let through = arcs[arc_pos].1;

    if wi > 0.0 && wj > 0.0 {
        points[i] = add(centre, scale(sub(points[i], centre), factor));
        points[j] = add(centre, scale(sub(points[j], centre), factor));
        arcs[arc_pos].1 = add(centre, scale(sub(through, centre), factor));
    } else if wi == 0.0 && wj > 0.0 {
        let new_centre = add(points[i], scale(sub(centre, points[i]), factor));
        points[j] = add(new_centre, scale(sub(points[j], centre), factor));
        arcs[arc_pos].1 = add(new_centre, scale(sub(through, centre), factor));
    } else if wj == 0.0 && wi > 0.0 {
        let new_centre = add(points[j], scale(sub(centre, points[j]), factor));
        points[i] = add(new_centre, scale(sub(points[i], centre), factor));
        arcs[arc_pos].1 = add(new_centre, scale(sub(through, centre), factor));
    } else {
        // Both endpoints are anchored: adjust `through` along the perpendicular bisector if feasible.
        let chord_len = points[i].distance(points[j]);
        if 2.0 * target_radius >= chord_len {
            let half = 0.5 * chord_len;
            let dist_to_mid = (target_radius * target_radius - half * half)
                .max(0.0)
                .sqrt();
            let mid = points[i].midpoint(points[j]);
            if let Some(u) = normalized(sub(points[j], points[i])) {
                let n = left_normal(u);
                let side = if dot(sub(through, mid), n) >= 0.0 {
                    1.0
                } else {
                    -1.0
                };
                let new_centre = add(mid, scale(n, -side * dist_to_mid));
                let radial_mid = scale(n, side * target_radius);
                arcs[arc_pos].1 = add(new_centre, radial_mid);
            }
        }
    }
}

fn project_equal_arcs(
    a: usize,
    b: usize,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    let (Some((a0, a1)), Some((b0, b1))) = (
        segment_vertex_indices(a, points, arcs),
        segment_vertex_indices(b, points, arcs),
    ) else {
        return;
    };
    let (Some((_, ra)), Some((_, rb))) = (arc_circle(a, points, arcs), arc_circle(b, points, arcs))
    else {
        return;
    };
    let wa = weights[a0] + weights[a1];
    let wb = weights[b0] + weights[b1];
    let w_total = wa + wb;
    if w_total <= 0.0 {
        return;
    }
    let target_radius = (wb * ra + wa * rb) / w_total;
    let frames = snapshot_arc_frames(points, arcs);
    if wa > 0.0 || arcs.iter().any(|(after, _)| *after == a) {
        scale_single_arc_to_radius(a, target_radius, points, arcs, weights);
    }
    if wb > 0.0 || arcs.iter().any(|(after, _)| *after == b) {
        scale_single_arc_to_radius(b, target_radius, points, arcs, weights);
    }
    refresh_other_arcs(points, arcs, &frames, Some(a), Some(b));
}

fn translate_arc_center(
    seg_idx: usize,
    target_centre: Point2,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    let Some((i, j)) = segment_vertex_indices(seg_idx, points, arcs) else {
        return;
    };
    let Some(arc_pos) = arcs.iter().position(|(after, _)| *after == seg_idx) else {
        return;
    };
    let Some((centre, radius)) = arc_circle(seg_idx, points, arcs) else {
        return;
    };
    let delta = sub(target_centre, centre);
    let wi = weights[i];
    let wj = weights[j];
    if wi > 0.0 && wj > 0.0 {
        points[i] = add(points[i], delta);
        points[j] = add(points[j], delta);
        arcs[arc_pos].1 = add(arcs[arc_pos].1, delta);
    } else if wi == 0.0 && wj > 0.0 {
        // Keep anchored `i` fixed; move `j` and `through` onto the circle centered at `target_centre`.
        let r = points[i].distance(target_centre);
        if r > 1e-12 {
            let scale_r = r / radius.max(1e-12);
            points[j] = add(target_centre, scale(sub(points[j], centre), scale_r));
            arcs[arc_pos].1 = add(target_centre, scale(sub(arcs[arc_pos].1, centre), scale_r));
        }
    } else if wj == 0.0 && wi > 0.0 {
        let r = points[j].distance(target_centre);
        if r > 1e-12 {
            let scale_r = r / radius.max(1e-12);
            points[i] = add(target_centre, scale(sub(points[i], centre), scale_r));
            arcs[arc_pos].1 = add(target_centre, scale(sub(arcs[arc_pos].1, centre), scale_r));
        }
    }
}

fn project_concentric(
    a: usize,
    target: ArcTarget,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    let Some((a0, a1)) = segment_vertex_indices(a, points, arcs) else {
        return;
    };
    let Some((ca, _)) = arc_circle(a, points, arcs) else {
        return;
    };
    match target {
        ArcTarget::ProjectedCircle { center, .. } => {
            if !point_is_finite(center) {
                return;
            }
            let frames = snapshot_arc_frames(points, arcs);
            translate_arc_center(a, center, points, arcs, weights);
            refresh_other_arcs(points, arcs, &frames, Some(a), None);
        }
        ArcTarget::SketchArc(b) => {
            if a == b {
                return;
            }
            let Some((b0, b1)) = segment_vertex_indices(b, points, arcs) else {
                return;
            };
            let Some((cb, _)) = arc_circle(b, points, arcs) else {
                return;
            };
            let wa = 0.5 * (weights[a0] + weights[a1]);
            let wb = 0.5 * (weights[b0] + weights[b1]);
            let w_sum = wa + wb;
            if w_sum <= 0.0 {
                return;
            }
            let target_centre = add(scale(ca, wb / w_sum), scale(cb, wa / w_sum));
            let frames = snapshot_arc_frames(points, arcs);
            translate_arc_center(a, target_centre, points, arcs, weights);
            translate_arc_center(b, target_centre, points, arcs, weights);
            refresh_other_arcs(points, arcs, &frames, Some(a), Some(b));
        }
    }
}

fn project_radius(
    arc: usize,
    target_radius: f64,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    if !target_radius.is_finite() || target_radius <= 0.0 || !is_arc_segment(arc, arcs) {
        return;
    }
    let Some((i, j)) = segment_vertex_indices(arc, points, arcs) else {
        return;
    };
    let Some(arc_pos) = arcs.iter().position(|(after, _)| *after == arc) else {
        return;
    };
    let chord_len = points[i].distance(points[j]);
    if !chord_len.is_finite() || chord_len <= 1e-12 {
        return;
    }
    // When the chord fits inside diameter `2 * target_radius` (including semicircles),
    // adjust only the `through` point along the perpendicular bisector so endpoints stay put
    // and line constraints on adjacent segments do not fight the radius solve.
    if 2.0 * target_radius >= chord_len - 1e-9 {
        let half = 0.5 * chord_len;
        let dist_to_mid = (target_radius * target_radius - half * half)
            .max(0.0)
            .sqrt();
        let mid = points[i].midpoint(points[j]);
        if let Some(u) = normalized(sub(points[j], points[i])) {
            let n = left_normal(u);
            let through = arcs[arc_pos].1;
            let side = if dot(sub(through, mid), n) >= 0.0 {
                1.0
            } else {
                -1.0
            };
            let sagitta = target_radius - dist_to_mid;
            let next_through = add(mid, scale(n, side * sagitta));
            if point_is_finite(next_through) {
                arcs[arc_pos].1 =
                    Point2::new(clean_zero(next_through.x), clean_zero(next_through.y));
            }
        }
        return;
    }

    if weights[i] > 0.0 || weights[j] > 0.0 {
        let frames = snapshot_arc_frames(points, arcs);
        scale_single_arc_to_radius(arc, target_radius, points, arcs, weights);
        refresh_other_arcs(points, arcs, &frames, Some(arc), None);
    }
}

fn project_constraint(
    constraint: &SketchConstraint,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    match constraint.kind {
        ConstraintKind::Horizontal { segment } => {
            if let Some((i, j)) = segment_vertex_indices(segment, points, arcs) {
                project_axis_alignment(i, j, points, arcs, weights, true);
            }
        }
        ConstraintKind::Vertical { segment } => {
            if let Some((i, j)) = segment_vertex_indices(segment, points, arcs) {
                project_axis_alignment(i, j, points, arcs, weights, false);
            }
        }
        ConstraintKind::Distance { a, b, value } => {
            if a < points.len() && b < points.len() && a != b && value.is_finite() && value > 0.0 {
                let frames = snapshot_arc_frames(points, arcs);
                project_distance_pair(a, b, value, points, weights);
                refresh_other_arcs(points, arcs, &frames, None, None);
            }
        }
        ConstraintKind::Equal { a, b } => {
            if a == b {
                return;
            }
            let a_arc = is_arc_segment(a, arcs);
            let b_arc = is_arc_segment(b, arcs);
            if a_arc && b_arc {
                project_equal_arcs(a, b, points, arcs, weights);
            } else if !a_arc && !b_arc {
                project_equal_lines(a, b, points, arcs, weights);
            }
        }
        ConstraintKind::Concentric { a, b } => {
            project_concentric(a, b, points, arcs, weights);
        }
        ConstraintKind::Parallel { a, b } => {
            project_parallel_or_perpendicular(a, b, false, points, arcs, weights);
        }
        ConstraintKind::Perpendicular { a, b } => {
            project_parallel_or_perpendicular(a, b, true, points, arcs, weights);
        }
        ConstraintKind::Fixed { vertex, x, y } => {
            if vertex < points.len() && x.is_finite() && y.is_finite() {
                let target = Point2::new(clean_zero(x), clean_zero(y));
                if points[vertex] != target {
                    let frames = snapshot_arc_frames(points, arcs);
                    points[vertex] = target;
                    refresh_other_arcs(points, arcs, &frames, None, None);
                }
            }
        }
        ConstraintKind::Tangent { line, arc } => {
            project_tangent(line, arc, points, arcs, weights);
        }
        ConstraintKind::Radius { arc, value } => {
            project_radius(arc, value, points, arcs, weights);
        }
    }
}

fn constraint_residual(
    constraint: &SketchConstraint,
    points: &[Point2],
    arcs: &[(usize, Point2)],
) -> f64 {
    match constraint.kind {
        ConstraintKind::Horizontal { segment } => {
            let Some((from, to)) = segment_endpoints(segment, points, arcs) else {
                return 0.0;
            };
            (to.y - from.y).abs()
        }
        ConstraintKind::Vertical { segment } => {
            let Some((from, to)) = segment_endpoints(segment, points, arcs) else {
                return 0.0;
            };
            (to.x - from.x).abs()
        }
        ConstraintKind::Distance { a, b, value } => {
            let (Some(&pa), Some(&pb)) = (points.get(a), points.get(b)) else {
                return 0.0;
            };
            (pa.distance(pb) - value).abs()
        }
        ConstraintKind::Equal { a, b } => {
            let a_arc = is_arc_segment(a, arcs);
            let b_arc = is_arc_segment(b, arcs);
            if a_arc && b_arc {
                match (arc_circle(a, points, arcs), arc_circle(b, points, arcs)) {
                    (Some((_, ra)), Some((_, rb))) => (ra - rb).abs(),
                    _ => 1.0,
                }
            } else if !a_arc && !b_arc {
                match (
                    segment_endpoints(a, points, arcs),
                    segment_endpoints(b, points, arcs),
                ) {
                    (Some((a0, a1)), Some((b0, b1))) => (a0.distance(a1) - b0.distance(b1)).abs(),
                    _ => 0.0,
                }
            } else {
                1.0
            }
        }
        ConstraintKind::Concentric { a, b } => {
            let Some((ca, _)) = arc_circle(a, points, arcs) else {
                return 1.0;
            };
            match b {
                ArcTarget::ProjectedCircle { center, .. } => ca.distance(center),
                ArcTarget::SketchArc(b_idx) => match arc_circle(b_idx, points, arcs) {
                    Some((cb, _)) => ca.distance(cb),
                    None => 1.0,
                },
            }
        }
        ConstraintKind::Parallel { a, b } => {
            if a == b || is_arc_segment(a, arcs) || is_arc_segment(b, arcs) {
                return 1.0;
            }
            let (Some((a0, a1)), Some((b0, b1))) = (
                segment_endpoints(a, points, arcs),
                segment_endpoints(b, points, arcs),
            ) else {
                return 0.0;
            };
            match (normalized(sub(a1, a0)), normalized(sub(b1, b0))) {
                (Some(ua), Some(ub)) => cross(ua, ub).abs(),
                _ => 1.0,
            }
        }
        ConstraintKind::Perpendicular { a, b } => {
            if a == b || is_arc_segment(a, arcs) || is_arc_segment(b, arcs) {
                return 1.0;
            }
            let (Some((a0, a1)), Some((b0, b1))) = (
                segment_endpoints(a, points, arcs),
                segment_endpoints(b, points, arcs),
            ) else {
                return 0.0;
            };
            match (normalized(sub(a1, a0)), normalized(sub(b1, b0))) {
                (Some(ua), Some(ub)) => dot(ua, ub).abs(),
                _ => 1.0,
            }
        }
        ConstraintKind::Fixed { vertex, x, y } => {
            let Some(&pt) = points.get(vertex) else {
                return 0.0;
            };
            pt.distance(Point2::new(x, y))
        }
        ConstraintKind::Tangent { line, arc } => {
            if line == arc || is_arc_segment(line, arcs) || !is_arc_segment(arc, arcs) {
                return 1.0;
            }
            match point_to_line_signed_clearance(arc, line, points, arcs) {
                Some(clearance) => clearance.abs(),
                None => 1.0,
            }
        }
        ConstraintKind::Radius { arc, value } => {
            if !is_arc_segment(arc, arcs) || !value.is_finite() || value <= 0.0 {
                return 1.0;
            }
            match arc_circle(arc, points, arcs) {
                Some((_, radius)) => (radius - value).abs(),
                None => 1.0,
            }
        }
    }
}

fn max_constraint_residual(
    points: &[Point2],
    arcs: &[(usize, Point2)],
    constraints: &[SketchConstraint],
) -> f64 {
    let mut max_err = 0.0_f64;
    for constraint in constraints {
        let err = constraint_residual(constraint, points, arcs);
        if !err.is_finite() {
            return f64::INFINITY;
        }
        max_err = max_err.max(err);
    }
    max_err
}

fn all_finite(points: &[Point2], arcs: &[(usize, Point2)]) -> bool {
    points.iter().all(|p| point_is_finite(*p)) && arcs.iter().all(|(_, p)| point_is_finite(*p))
}

fn central_diff_arc_rows(
    points: &[Point2],
    vertex_indices: &[usize],
    eval: impl Fn(&[Point2]) -> Option<Vec<f64>>,
    row_count: usize,
) -> Vec<Vec<f64>> {
    let cols = 2 * points.len();
    let mut rows = vec![vec![0.0; cols]; row_count];
    let mut scratch = points.to_vec();
    for &v in vertex_indices {
        if v >= points.len() {
            continue;
        }
        let scale_v = points[v].x.abs().max(points[v].y.abs()).max(1.0);
        let h = 1e-5 * scale_v;
        for axis in 0..2 {
            let orig = if axis == 0 {
                scratch[v].x
            } else {
                scratch[v].y
            };
            if axis == 0 {
                scratch[v].x = orig + h;
            } else {
                scratch[v].y = orig + h;
            }
            let plus = eval(&scratch);
            if axis == 0 {
                scratch[v].x = orig - h;
            } else {
                scratch[v].y = orig - h;
            }
            let minus = eval(&scratch);
            if axis == 0 {
                scratch[v].x = orig;
            } else {
                scratch[v].y = orig;
            }
            if let (Some(vp), Some(vm)) = (plus, minus) {
                for r in 0..row_count {
                    let deriv = (vp[r] - vm[r]) / (2.0 * h);
                    if deriv.is_finite() {
                        rows[r][2 * v + axis] = deriv;
                    }
                }
            }
        }
    }
    rows
}

/// Solve `points` and `arcs` against `constraints` using
/// [`cadio_kernel::constraint::SketchSystem2`] with default [`SolveOptions`].
pub fn solve_constraints(
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    constraints: &[SketchConstraint],
    anchored_vertices: &[usize],
    pinned: Option<usize>,
) -> SolveReport {
    solve_constraints_with_options(
        points,
        arcs,
        constraints,
        anchored_vertices,
        pinned,
        &SolveOptions::default(),
    )
}

/// Solve `points` and `arcs` (mixed straight segments and circular arcs) against
/// `constraints` via [`cadio_kernel::constraint::SketchSystem2`], reporting DOF, rank,
/// residual, iteration count, and [`ConstraintStatus`].
pub fn solve_constraints_with_options(
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    constraints: &[SketchConstraint],
    anchored_vertices: &[usize],
    pinned: Option<usize>,
    options: &SolveOptions,
) -> SolveReport {
    solve_mixed_system2(
        points,
        arcs,
        None,
        &[],
        constraints,
        anchored_vertices,
        pinned,
        options,
    )
}

/// Solve mixed 2D geometry (`points`, optional explicit `lines`, `arcs`, and standalone
/// `circles`) against `constraints` via [`cadio_kernel::constraint::SketchSystem2`].
#[allow(clippy::too_many_arguments)]
pub fn solve_mixed_system2(
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    explicit_lines: Option<&[[usize; 2]]>,
    circles: &[(Point2, f64)],
    constraints: &[SketchConstraint],
    anchored_vertices: &[usize],
    pinned: Option<usize>,
    options: &SolveOptions,
) -> SolveReport {
    let mut had_non_finite = false;
    for pt in points.iter_mut() {
        if !point_is_finite(*pt) {
            *pt = Point2::new(0.0, 0.0);
            had_non_finite = true;
        }
    }
    for (_, through) in arcs.iter_mut() {
        if !point_is_finite(*through) {
            *through = Point2::new(0.0, 0.0);
            had_non_finite = true;
        }
    }
    for &(center, radius) in circles {
        if !point_is_finite(center) || !radius.is_finite() || radius <= 0.0 {
            had_non_finite = true;
        }
    }

    if points.is_empty() && circles.is_empty() {
        return SolveReport {
            status: if had_non_finite {
                ConstraintStatus::OverConstrained
            } else {
                ConstraintStatus::UnderConstrained(0)
            },
            dof: 0,
            rank: 0,
            residual: if had_non_finite { 1.0 } else { 0.0 },
            iterations: 0,
            conflicting_constraints: Vec::new(),
        };
    }

    let mut weights = vec![1.0; points.len()];
    for &anchor in anchored_vertices {
        if anchor < weights.len() {
            weights[anchor] = 0.0;
        }
    }
    for constraint in constraints {
        if let ConstraintKind::Fixed { vertex, .. } = constraint.kind
            && vertex < weights.len()
        {
            weights[vertex] = 0.0;
        }
    }
    if let Some(dragged) = pinned
        && dragged < weights.len()
        && weights[dragged] > 0.0
    {
        weights[dragged] = PINNED_VERTEX_WEIGHT;
    }

    // Snapshot original arc turn & chord orientation so reconstructed `through` points keep
    // their side of the chord after `SketchSystem2` updates circle centers/radii.
    let orig_turns: BTreeMap<usize, Turn> = arcs
        .iter()
        .filter_map(|&(seg_idx, through)| {
            let (from, to) = segment_endpoints(seg_idx, points, arcs)?;
            match Segment::arc_through(from, through, to).ok()? {
                Segment::Arc { turn, .. } => Some((seg_idx, turn)),
                Segment::Line { .. } => None,
            }
        })
        .collect();

    // Warm-start with bounded Gauss-Seidel passes when constraints are present so large
    // concentric shifts (e.g. translating an unpinned circle) or pinned vertex drags land in
    // the intended branch before exact nonlinear Levenberg-Marquardt convergence.
    let mut last_finite_pts = points.to_vec();
    let mut last_finite_arcs = arcs.to_vec();
    if !constraints.is_empty() {
        for _ in 0..16 {
            let err = max_constraint_residual(points, arcs, constraints);
            if !err.is_finite() {
                had_non_finite = true;
                break;
            }
            if err < EARLY_STOP_TOL {
                break;
            }
            for constraint in constraints {
                project_constraint(constraint, points, arcs, &weights);
            }
            if constraints.len() > 1 {
                for constraint in constraints.iter().rev() {
                    project_constraint(constraint, points, arcs, &weights);
                }
            }
            if !all_finite(points, arcs) {
                points.copy_from_slice(&last_finite_pts);
                arcs.copy_from_slice(&last_finite_arcs);
                had_non_finite = true;
                break;
            }
            last_finite_pts.copy_from_slice(points);
            last_finite_arcs.copy_from_slice(arcs);
        }
    }

    // Build and solve the exact coupled nonlinear system via `SketchSystem2`.
    let mut sys = SketchSystem2::new();
    for pt in points.iter() {
        if sys.add_point(pt.x, pt.y).is_err() {
            had_non_finite = true;
            let _ = sys.add_point(0.0, 0.0);
        }
    }

    let seg_count = segment_count(points, arcs);
    let mut seg_lines: BTreeMap<usize, usize> = BTreeMap::new();
    let mut arc_circles: BTreeMap<usize, usize> = BTreeMap::new();

    if let Some(line_pairs) = explicit_lines {
        for (idx, &[a, b]) in line_pairs.iter().enumerate() {
            if let Ok(lid) = sys.add_line(a, b) {
                seg_lines.insert(idx, lid);
            } else {
                had_non_finite = true;
            }
        }
    }

    for &(center, radius) in circles {
        if point_is_finite(center) && radius.is_finite() && radius > 0.0 {
            let _ = sys.add_circle(center.x, center.y, radius);
        } else {
            had_non_finite = true;
        }
    }

    // Identify which arc segments participate in circle constraints so passive unreferenced
    // fillet/slot arcs preserve their chord-frame bulge without adding spurious circle DOFs.
    let mut active_arc_segs: BTreeSet<usize> = BTreeSet::new();
    for c in constraints {
        match c.kind {
            ConstraintKind::Equal { a, b } => {
                if is_arc_segment(a, arcs) && is_arc_segment(b, arcs) {
                    active_arc_segs.insert(a);
                    active_arc_segs.insert(b);
                }
            }
            ConstraintKind::Concentric { a, b } => {
                if is_arc_segment(a, arcs) {
                    active_arc_segs.insert(a);
                }
                if let ArcTarget::SketchArc(b_idx) = b
                    && is_arc_segment(b_idx, arcs)
                {
                    active_arc_segs.insert(b_idx);
                }
            }
            ConstraintKind::Tangent { arc, .. } | ConstraintKind::Radius { arc, .. }
                if is_arc_segment(arc, arcs) =>
            {
                active_arc_segs.insert(arc);
            }
            _ => {}
        }
    }

    for seg in 0..seg_count {
        let Some((a, b)) = segment_vertex_indices(seg, points, arcs) else {
            continue;
        };
        if active_arc_segs.contains(&seg) {
            if let Some((centre, radius)) = arc_circle(seg, points, arcs)
                && let Ok(cid) = sys.add_circle(centre.x, centre.y, radius.max(1e-6))
            {
                let _ = sys.point_on_circle(a, cid);
                let _ = sys.point_on_circle(b, cid);
                arc_circles.insert(seg, cid);
            } else {
                had_non_finite = true;
            }
        } else if explicit_lines.is_none()
            && !is_arc_segment(seg, arcs)
            && let Ok(lid) = sys.add_line(a, b)
        {
            seg_lines.insert(seg, lid);
        }
    }

    // Deduplicated anchor / fixed point constraints.
    let mut fixed_vertices: BTreeSet<usize> = BTreeSet::new();
    for &anchor in anchored_vertices {
        if anchor < points.len() && fixed_vertices.insert(anchor) {
            let _ = sys.fixed_point(
                anchor,
                KernelPoint2::new(points[anchor].x, points[anchor].y),
            );
        }
    }
    for c in constraints {
        if let ConstraintKind::Fixed { vertex, x, y } = c.kind {
            if vertex < points.len() && x.is_finite() && y.is_finite() {
                if fixed_vertices.insert(vertex) {
                    let _ = sys.fixed_point(vertex, KernelPoint2::new(x, y));
                } else {
                    // Explicit second Fixed on same vertex (or anchored vertex): add directly so
                    // conflicting targets are detected by `SketchSystem2` as Inconsistent.
                    let _ = sys.fixed_point(vertex, KernelPoint2::new(x, y));
                }
            } else {
                had_non_finite = true;
            }
        }
    }

    // Helper closure for attaching a 0-redundancy center point `M` to circle `cid` via two
    // orthogonal chords whose midpoints are `M`.
    let attach_circle_center = |sys: &mut SketchSystem2, cid: usize, center_pt: usize| {
        let Ok(c) = sys.circle(cid) else {
            return;
        };
        let r = c.r.max(1e-3);
        let (Ok(p1), Ok(q1), Ok(p2), Ok(q2)) = (
            sys.add_point(c.cx - r, c.cy),
            sys.add_point(c.cx + r, c.cy),
            sys.add_point(c.cx, c.cy - r),
            sys.add_point(c.cx, c.cy + r),
        ) else {
            return;
        };
        let (Ok(d1), Ok(d2)) = (sys.add_line(p1, q1), sys.add_line(p2, q2)) else {
            return;
        };
        let _ = sys.point_on_circle(p1, cid);
        let _ = sys.point_on_circle(q1, cid);
        let _ = sys.point_on_circle(p2, cid);
        let _ = sys.point_on_circle(q2, cid);
        let _ = sys.midpoint(center_pt, d1);
        let _ = sys.midpoint(center_pt, d2);
        let _ = sys.horizontal(d1);
        let _ = sys.vertical(d2);
    };

    // Track per-circle shared center points so Concentric chains reuse one center point.
    let mut circle_centers: BTreeMap<usize, usize> = BTreeMap::new();
    let ensure_line = |sys: &mut SketchSystem2,
                       seg_lines: &mut BTreeMap<usize, usize>,
                       seg: usize,
                       points: &[Point2],
                       arcs: &[(usize, Point2)]|
     -> Option<usize> {
        if let Some(&lid) = seg_lines.get(&seg) {
            return Some(lid);
        }
        let (a, b) = segment_vertex_indices(seg, points, arcs)?;
        let lid = sys.add_line(a, b).ok()?;
        seg_lines.insert(seg, lid);
        Some(lid)
    };

    for c in constraints {
        match c.kind {
            ConstraintKind::Horizontal { segment } => {
                if let Some(lid) = ensure_line(&mut sys, &mut seg_lines, segment, points, arcs) {
                    let _ = sys.horizontal(lid);
                }
            }
            ConstraintKind::Vertical { segment } => {
                if let Some(lid) = ensure_line(&mut sys, &mut seg_lines, segment, points, arcs) {
                    let _ = sys.vertical(lid);
                }
            }
            ConstraintKind::Distance { a, b, value } => {
                if a < points.len()
                    && b < points.len()
                    && a != b
                    && value.is_finite()
                    && value > 0.0
                {
                    let _ = sys.distance(a, b, value);
                } else {
                    had_non_finite = true;
                }
            }
            ConstraintKind::Equal { a, b } => {
                if a == b {
                    had_non_finite = true;
                    continue;
                }
                let a_arc = is_arc_segment(a, arcs);
                let b_arc = is_arc_segment(b, arcs);
                if !a_arc && !b_arc {
                    if let (Some(la), Some(lb)) = (
                        ensure_line(&mut sys, &mut seg_lines, a, points, arcs),
                        ensure_line(&mut sys, &mut seg_lines, b, points, arcs),
                    ) {
                        let _ = sys.equal_length(la, lb);
                    }
                } else if a_arc
                    && b_arc
                    && let (Some(&ca), Some(&cb)) = (arc_circles.get(&a), arc_circles.get(&b))
                {
                    let _ = sys.equal_radius(ca, cb);
                } else {
                    had_non_finite = true;
                }
            }
            ConstraintKind::Concentric { a, b } => {
                let Some(&ca) = arc_circles.get(&a) else {
                    had_non_finite = true;
                    continue;
                };
                match b {
                    ArcTarget::ProjectedCircle { center, .. } => {
                        if !point_is_finite(center) {
                            had_non_finite = true;
                            continue;
                        }
                        let center_pt = if let Some(&pt_id) = circle_centers.get(&ca) {
                            pt_id
                        } else if let Ok(pt_id) = sys.add_point(center.x, center.y) {
                            attach_circle_center(&mut sys, ca, pt_id);
                            circle_centers.insert(ca, pt_id);
                            pt_id
                        } else {
                            continue;
                        };
                        let _ = sys.fixed_point(center_pt, KernelPoint2::new(center.x, center.y));
                    }
                    ArcTarget::SketchArc(b_idx) => {
                        if a == b_idx {
                            had_non_finite = true;
                            continue;
                        }
                        let Some(&cb) = arc_circles.get(&b_idx) else {
                            had_non_finite = true;
                            continue;
                        };
                        if let Some(&center_pt) = circle_centers.get(&ca) {
                            match circle_centers.entry(cb) {
                                std::collections::btree_map::Entry::Vacant(entry) => {
                                    attach_circle_center(&mut sys, cb, center_pt);
                                    entry.insert(center_pt);
                                }
                                std::collections::btree_map::Entry::Occupied(entry) => {
                                    let other_pt = *entry.get();
                                    if other_pt != center_pt {
                                        let _ = sys.coincident(center_pt, other_pt);
                                    }
                                }
                            }
                        } else if let Some(&center_pt) = circle_centers.get(&cb) {
                            attach_circle_center(&mut sys, ca, center_pt);
                            circle_centers.insert(ca, center_pt);
                        } else if let Ok(c_data) = sys.circle(ca)
                            && let Ok(center_pt) = sys.add_point(c_data.cx, c_data.cy)
                        {
                            attach_circle_center(&mut sys, ca, center_pt);
                            attach_circle_center(&mut sys, cb, center_pt);
                            circle_centers.insert(ca, center_pt);
                            circle_centers.insert(cb, center_pt);
                        }
                    }
                }
            }
            ConstraintKind::Parallel { a, b } => {
                if a == b || is_arc_segment(a, arcs) || is_arc_segment(b, arcs) {
                    had_non_finite = true;
                    continue;
                }
                if let (Some(la), Some(lb)) = (
                    ensure_line(&mut sys, &mut seg_lines, a, points, arcs),
                    ensure_line(&mut sys, &mut seg_lines, b, points, arcs),
                ) {
                    let _ = sys.parallel(la, lb);
                }
            }
            ConstraintKind::Perpendicular { a, b } => {
                if a == b || is_arc_segment(a, arcs) || is_arc_segment(b, arcs) {
                    had_non_finite = true;
                    continue;
                }
                if let (Some(la), Some(lb)) = (
                    ensure_line(&mut sys, &mut seg_lines, a, points, arcs),
                    ensure_line(&mut sys, &mut seg_lines, b, points, arcs),
                ) {
                    let _ = sys.perpendicular(la, lb);
                }
            }
            ConstraintKind::Fixed { .. } => {}
            ConstraintKind::Tangent { line, arc } => {
                if line == arc || is_arc_segment(line, arcs) || !is_arc_segment(arc, arcs) {
                    had_non_finite = true;
                    continue;
                }
                if let (Some(lid), Some(&cid)) = (
                    ensure_line(&mut sys, &mut seg_lines, line, points, arcs),
                    arc_circles.get(&arc),
                ) {
                    let _ = sys.tangent_line_circle(lid, cid);
                } else {
                    had_non_finite = true;
                }
            }
            ConstraintKind::Radius { arc, value } => {
                if !value.is_finite() || value <= 0.0 {
                    had_non_finite = true;
                    continue;
                }
                let Some(&cid) = arc_circles.get(&arc) else {
                    had_non_finite = true;
                    continue;
                };
                // Reference circle of exact radius `value` pinned by 3 fixed points (0 extra DOF).
                if let (Ok(q0), Ok(q1), Ok(q2), Ok(ref_c)) = (
                    sys.add_point(0.0, value),
                    sys.add_point(value, 0.0),
                    sys.add_point(-value, 0.0),
                    sys.add_circle(0.0, 0.0, value),
                ) {
                    let _ = sys.fixed_point(q0, KernelPoint2::new(0.0, value));
                    let _ = sys.fixed_point(q1, KernelPoint2::new(value, 0.0));
                    let _ = sys.fixed_point(q2, KernelPoint2::new(-value, 0.0));
                    let _ = sys.point_on_circle(q0, ref_c);
                    let _ = sys.point_on_circle(q1, ref_c);
                    let _ = sys.point_on_circle(q2, ref_c);
                    let _ = sys.equal_radius(cid, ref_c);
                }
            }
        }
    }

    let frames = snapshot_arc_frames(points, arcs);
    let kernel_report = match sys.solve(options) {
        Ok(report) => report,
        Err(_) => {
            return SolveReport {
                status: ConstraintStatus::OverConstrained,
                dof: 0,
                rank: 0,
                residual: 1.0,
                iterations: 0,
                conflicting_constraints: Vec::new(),
            };
        }
    };

    // Write back solved point positions and reconstruct arc `through` midpoints.
    let solved_pts = sys.points();
    for (idx, pt) in points.iter_mut().enumerate() {
        if let Some(sp) = solved_pts.get(idx)
            && sp.x.is_finite()
            && sp.y.is_finite()
        {
            let snap_zero = |v: f64| if v.abs() <= 1e-12 { 0.0 } else { clean_zero(v) };
            if anchored_vertices.contains(&idx) && (sp.x - pt.x).hypot(sp.y - pt.y) < 1e-9 {
                *pt = Point2::new(clean_zero(pt.x), clean_zero(pt.y));
            } else {
                *pt = Point2::new(snap_zero(sp.x), snap_zero(sp.y));
            }
        } else {
            had_non_finite = true;
        }
    }

    // Update active circles' `through` points from solved `Circle2` centers/radii.
    let n_pts = points.len();
    for (arc_pos, (seg_idx, through)) in arcs.iter_mut().enumerate() {
        if let Some(&cid) = arc_circles.get(seg_idx)
            && let Ok(c) = sys.circle(cid)
            && n_pts >= 2
            && *seg_idx < n_pts
        {
            let a = *seg_idx;
            let b = (*seg_idx + 1) % n_pts;
            let turn = orig_turns.get(seg_idx).copied().unwrap_or(Turn::Ccw);
            let candidate =
                arc_through_midpoint(Point2::new(c.cx, c.cy), c.r, points[a], points[b], turn);
            if point_is_finite(candidate) {
                *through = candidate;
            }
        } else if let Some(frame) = frames.get(arc_pos) {
            let from = points[frame.from_idx];
            let to = points[frame.to_idx];
            if from != frame.old_from || to != frame.old_to {
                let chord = sub(to, from);
                let half_len = 0.5 * norm(chord);
                if let Some(u) = normalized(chord)
                    && half_len > 1e-12
                {
                    let mid = from.midpoint(to);
                    let n = left_normal(u);
                    let rel = scale(
                        add(scale(u, frame.t_coeff), scale(n, frame.n_coeff)),
                        half_len,
                    );
                    let next_t = add(mid, rel);
                    if point_is_finite(next_t) {
                        *through = next_t;
                    }
                }
            }
        }
    }

    let model_residual = max_constraint_residual(points, arcs, constraints);
    let residual = if model_residual.is_finite() {
        model_residual.max(kernel_report.residual)
    } else {
        had_non_finite = true;
        1.0
    };

    let conflicting_constraints = match &kernel_report.status {
        KernelConstraintStatus::Inconsistent {
            conflicting_constraints,
            ..
        } => conflicting_constraints.clone(),
        _ => Vec::new(),
    };

    let status = if had_non_finite
        || matches!(
            kernel_report.status,
            KernelConstraintStatus::Inconsistent { .. }
        )
        || residual > OVERCONSTRAINED_TOL
    {
        ConstraintStatus::OverConstrained
    } else if kernel_report.dof == 0 {
        ConstraintStatus::FullyConstrained
    } else {
        ConstraintStatus::UnderConstrained(kernel_report.dof)
    };

    SolveReport {
        status,
        dof: kernel_report.dof,
        rank: kernel_report.rank,
        residual,
        iterations: kernel_report.iterations,
        conflicting_constraints,
    }
}

/// Generate `count - 1` linearly stepped copies of `points` along `direction` by `spacing`.
pub fn pattern_points_linear(
    points: &[Point2],
    direction: [f64; 2],
    count: usize,
    spacing: f64,
) -> Result<Vec<Vec<Point2>>, String> {
    if count < 2 {
        return Err("linear sketch pattern requires `count` of at least 2".to_owned());
    }
    if !spacing.is_finite() || spacing.abs() <= 1e-9 {
        return Err("linear sketch pattern `spacing` must be finite and non-zero".to_owned());
    }
    if !direction[0].is_finite() || !direction[1].is_finite() {
        return Err("linear sketch pattern `direction` must be finite".to_owned());
    }
    let dir = normalized(Point2::new(direction[0], direction[1]))
        .ok_or_else(|| "linear sketch pattern `direction` must be non-zero".to_owned())?;
    let mut out = Vec::with_capacity(count - 1);
    for step in 1..count {
        let offset = scale(dir, spacing * step as f64);
        let shifted = points
            .iter()
            .map(|&p| Point2::new(clean_zero(p.x + offset.x), clean_zero(p.y + offset.y)))
            .collect();
        out.push(shifted);
    }
    Ok(out)
}

/// Generate `count - 1` circularly stepped copies of `points` rotated around `center`.
pub fn pattern_points_circular(
    points: &[Point2],
    center: [f64; 2],
    count: usize,
    angle_degrees: f64,
) -> Result<Vec<Vec<Point2>>, String> {
    if count < 2 {
        return Err("circular sketch pattern requires `count` of at least 2".to_owned());
    }
    if !center[0].is_finite() || !center[1].is_finite() {
        return Err("circular sketch pattern `center` must be finite".to_owned());
    }
    if !angle_degrees.is_finite() || angle_degrees.abs() <= 1e-9 {
        return Err(
            "circular sketch pattern `angle_degrees` must be finite and non-zero".to_owned(),
        );
    }
    let step_deg = if (angle_degrees.abs() - 360.0).abs() <= 1e-6 {
        angle_degrees / (count as f64)
    } else {
        angle_degrees / ((count - 1) as f64)
    };
    let mut out = Vec::with_capacity(count - 1);
    for step in 1..count {
        let theta = (step_deg * step as f64).to_radians();
        let (s, c) = theta.sin_cos();
        let rotated = points
            .iter()
            .map(|&p| {
                let dx = p.x - center[0];
                let dy = p.y - center[1];
                Point2::new(
                    clean_zero(center[0] + dx * c - dy * s),
                    clean_zero(center[1] + dx * s + dy * c),
                )
            })
            .collect();
        out.push(rotated);
    }
    Ok(out)
}

/// Projected 3D geometry reference in sketch plane `(u, v)` coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProjectedReference {
    ProjectedSegment {
        #[schemars(with = "Point2Schema")]
        a: Point2,
        #[schemars(with = "Point2Schema")]
        b: Point2,
    },
    ProjectedCircle {
        #[schemars(with = "Point2Schema")]
        center: Point2,
        radius: f64,
    },
}

fn vec3_is_finite(v: [f64; 3]) -> bool {
    v[0].is_finite() && v[1].is_finite() && v[2].is_finite()
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale3(v: [f64; 3], s: f64) -> [f64; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize3(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = dot3(v, v).sqrt();
    if !len.is_finite() || len <= 1e-12 {
        None
    } else {
        Some([v[0] / len, v[1] / len, v[2] / len])
    }
}

fn plane_frame_axes(u_axis: [f64; 3], v_axis: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let u = normalize3(u_axis).unwrap_or([1.0, 0.0, 0.0]);
    let v = normalize3(sub3(v_axis, scale3(u, dot3(v_axis, u))))
        .or_else(|| normalize3(v_axis))
        .unwrap_or([0.0, 1.0, 0.0]);
    (u, v)
}

fn project_point_with_axes(origin: [f64; 3], u: [f64; 3], v: [f64; 3], p: [f64; 3]) -> Point2 {
    let d = sub3(p, origin);
    Point2::new(clean_zero(dot3(d, u)), clean_zero(dot3(d, v)))
}

/// Project a 3D line segment `[p0, p1]` onto the sketch plane defined by `(origin, u_axis, v_axis)`.
pub fn project_3d_line_to_sketch(
    origin: [f64; 3],
    u_axis: [f64; 3],
    v_axis: [f64; 3],
    p0: [f64; 3],
    p1: [f64; 3],
) -> ProjectedReference {
    let (u, v) = plane_frame_axes(u_axis, v_axis);
    ProjectedReference::ProjectedSegment {
        a: project_point_with_axes(origin, u, v, p0),
        b: project_point_with_axes(origin, u, v, p1),
    }
}

/// Project a 3D circle onto the sketch plane when its axis is coplanar/parallel to the plane normal,
/// returning `ProjectedReference::ProjectedCircle` ready for `ArcTarget::ProjectedCircle`.
pub fn project_3d_circle_to_sketch(
    origin: [f64; 3],
    u_axis: [f64; 3],
    v_axis: [f64; 3],
    center: [f64; 3],
    axis: [f64; 3],
    radius: f64,
) -> Option<ProjectedReference> {
    if !radius.is_finite()
        || radius <= 0.0
        || !vec3_is_finite(origin)
        || !vec3_is_finite(u_axis)
        || !vec3_is_finite(v_axis)
        || !vec3_is_finite(center)
        || !vec3_is_finite(axis)
    {
        return None;
    }
    let u = normalize3(u_axis)?;
    let v = normalize3(sub3(v_axis, scale3(u, dot3(v_axis, u))))?;
    let plane_normal = normalize3(cross3(u, v))?;
    let circle_axis = normalize3(axis)?;
    if dot3(circle_axis, plane_normal).abs() < 0.999 {
        return None;
    }
    let projected_center = project_point_with_axes(origin, u, v, center);
    point_is_finite(projected_center).then_some(ProjectedReference::ProjectedCircle {
        center: projected_center,
        radius,
    })
}

/// Trim the portion of segment `(seg_a, seg_b)` closest to `pick` between adjacent intersections
/// with `cutters`, returning the surviving 2D sub-segments in order.
pub fn trim_segment_at_intersections(
    seg_a: Point2,
    seg_b: Point2,
    cutters: &[(Point2, Point2)],
    pick: Point2,
) -> Vec<(Point2, Point2)> {
    if !point_is_finite(seg_a) || !point_is_finite(seg_b) || !point_is_finite(pick) {
        return Vec::new();
    }
    let d1 = sub(seg_b, seg_a);
    let len_sq = dot(d1, d1);
    if !len_sq.is_finite() || len_sq <= 1e-12 {
        return Vec::new();
    }

    let mut cuts: Vec<f64> = Vec::new();
    for &(c0, c1) in cutters {
        if !point_is_finite(c0) || !point_is_finite(c1) {
            continue;
        }
        let d2 = sub(c1, c0);
        let denom = cross(d1, d2);
        if denom.abs() <= 1e-12 {
            continue;
        }
        let delta = sub(c0, seg_a);
        let t = cross(delta, d2) / denom;
        let s = cross(delta, d1) / denom;
        if (-1e-9..=1.0 + 1e-9).contains(&s) && (1e-6..=1.0 - 1e-6).contains(&t) {
            cuts.push(t);
        }
    }
    cuts.sort_by(|a, b| a.total_cmp(b));
    cuts.dedup_by(|a, b| (*a - *b).abs() <= 1e-6);

    if cuts.is_empty() {
        return vec![(seg_a, seg_b)];
    }

    let t_pick = (dot(sub(pick, seg_a), d1) / len_sq).clamp(0.0, 1.0);
    let mut bounds = Vec::with_capacity(cuts.len() + 2);
    bounds.push(0.0);
    bounds.extend(cuts);
    bounds.push(1.0);

    let trim_idx = bounds
        .windows(2)
        .position(|w| t_pick <= w[1] + 1e-12)
        .unwrap_or(bounds.len() - 2);
    let t_lo = bounds[trim_idx];
    let t_hi = bounds[trim_idx + 1];

    let clean_pt = |p: Point2| Point2::new(clean_zero(p.x), clean_zero(p.y));
    let mut out = Vec::new();
    if t_lo > 1e-6 {
        out.push((clean_pt(seg_a), clean_pt(add(seg_a, scale(d1, t_lo)))));
    }
    if t_hi < 1.0 - 1e-6 {
        out.push((clean_pt(add(seg_a, scale(d1, t_hi))), clean_pt(seg_b)));
    }
    out
}

/// Mirror 2D `points` across the infinite line passing through `a` and `b`.
pub fn mirror_points_across_line(points: &[Point2], a: Point2, b: Point2) -> Vec<Point2> {
    if !point_is_finite(a) || !point_is_finite(b) {
        return points.to_vec();
    }
    let Some(dir) = normalized(sub(b, a)) else {
        return points.to_vec();
    };
    points
        .iter()
        .map(|&p| {
            if !point_is_finite(p) {
                return p;
            }
            let proj = add(a, scale(dir, dot(sub(p, a), dir)));
            let reflected = sub(scale(proj, 2.0), p);
            Point2::new(clean_zero(reflected.x), clean_zero(reflected.y))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile_from(points: &[Point2], arcs: &[(usize, Point2)]) -> Profile {
        let segments = segments_from_loop(points, arcs).expect("valid loop segments");
        let profile = Profile::from_segments(segments);
        profile.check().expect("profile passes check()");
        profile
    }

    fn circle_fixture(center: Point2, radius: f64) -> (Vec<Point2>, Vec<(usize, Point2)>) {
        let d = radius * std::f64::consts::FRAC_1_SQRT_2;
        let pts = vec![
            Point2::new(center.x + d, center.y + d),
            Point2::new(center.x - d, center.y - d),
        ];
        let arcs = vec![
            (0, Point2::new(center.x - d, center.y + d)),
            (1, Point2::new(center.x + d, center.y - d)),
        ];
        (pts, arcs)
    }

    #[test]
    fn center_rect_points_builds_ccw_and_rejects_degenerate() {
        let pts = center_rect_points(Point2::new(3.0, -2.0), 4.0, 2.5).expect("valid center rect");
        assert_eq!(pts.len(), 4);
        assert_eq!(pts[0], Point2::new(-1.0, -4.5));
        assert_eq!(pts[1], Point2::new(7.0, -4.5));
        assert_eq!(pts[2], Point2::new(7.0, 0.5));
        assert_eq!(pts[3], Point2::new(-1.0, 0.5));
        let profile = profile_from(&pts, &[]);
        assert!((profile.area() - 40.0).abs() < 1e-9);

        assert!(center_rect_points(Point2::new(0.0, 0.0), 0.049, 1.0).is_err());
        assert!(center_rect_points(Point2::new(0.0, 0.0), 1.0, 0.049).is_err());
        assert!(center_rect_points(Point2::new(f64::NAN, 0.0), 1.0, 1.0).is_err());
        assert!(center_rect_points(Point2::new(0.0, 0.0), f64::INFINITY, 1.0).is_err());
    }

    #[test]
    fn slot_profile_matches_model_topology_and_checks() {
        let (pts, arcs) =
            slot_profile(Point2::new(-4.0, 0.0), Point2::new(4.0, 0.0), 2.0).expect("valid slot");
        assert_eq!(pts.len(), 4);
        assert_eq!(arcs.len(), 2);
        let profile = profile_from(&pts, &arcs);
        let expected_area = 8.0 * 4.0 + std::f64::consts::PI * 4.0;
        assert!((profile.area() - expected_area).abs() < 1e-9);

        // Tilted slot also passes Profile::check() cleanly.
        let (t_pts, t_arcs) = slot_profile(Point2::new(-3.0, 1.0), Point2::new(5.0, 7.0), 1.5)
            .expect("valid tilted slot");
        let t_profile = profile_from(&t_pts, &t_arcs);
        let expected_tilted = 10.0 * 3.0 + std::f64::consts::PI * 2.25;
        assert!((t_profile.area() - expected_tilted).abs() < 1e-9);

        assert!(slot_profile(Point2::new(0.0, 0.0), Point2::new(0.01, 0.0), 1.0).is_err());
        assert!(slot_profile(Point2::new(0.0, 0.0), Point2::new(5.0, 0.0), 0.04).is_err());
        assert!(slot_profile(Point2::new(f64::NAN, 0.0), Point2::new(5.0, 0.0), 1.0).is_err());
    }

    #[test]
    fn offset_profile_loop_handles_rect_circle_slot_and_collapsing_controls() {
        // 1. Rectangle outward and inward
        let rect = center_rect_points(Point2::new(2.0, -1.0), 4.0, 3.0).unwrap();
        let (out_pts, out_arcs) = offset_profile_loop(&rect, &[], 1.5).expect("rect outward");
        assert!(out_arcs.is_empty());
        let out_prof = profile_from(&out_pts, &out_arcs);
        assert!((out_prof.area() - 11.0 * 9.0).abs() < 1e-9);

        let (in_pts, in_arcs) = offset_profile_loop(&rect, &[], -1.0).expect("rect inward");
        let in_prof = profile_from(&in_pts, &in_arcs);
        assert!((in_prof.area() - 6.0 * 4.0).abs() < 1e-9);

        // Collapse / double-inversion negative controls on rectangle
        assert!(offset_profile_loop(&rect, &[], -3.0).is_err());
        assert!(offset_profile_loop(&rect, &[], -4.5).is_err());

        // 2. Circle outward and inward
        let (c_pts, c_arcs) = circle_fixture(Point2::new(3.0, -2.0), 4.5);
        let (c_out_pts, c_out_arcs) =
            offset_profile_loop(&c_pts, &c_arcs, 1.5).expect("circle outward");
        let c_out_prof = profile_from(&c_out_pts, &c_out_arcs);
        assert!((c_out_prof.area() - std::f64::consts::PI * 36.0).abs() < 1e-9);

        let (c_in_pts, c_in_arcs) =
            offset_profile_loop(&c_pts, &c_arcs, -4.0).expect("circle inward");
        let c_in_prof = profile_from(&c_in_pts, &c_in_arcs);
        assert!((c_in_prof.area() - std::f64::consts::PI * 0.25).abs() < 1e-9);

        // Collapsing circle radius (< 0.05) refuses cleanly
        assert!(offset_profile_loop(&c_pts, &c_arcs, -4.46).is_err());
        assert!(offset_profile_loop(&c_pts, &c_arcs, -5.0).is_err());

        // 3. Slot outward and inward
        let (s_pts, s_arcs) =
            slot_profile(Point2::new(-3.0, 1.0), Point2::new(5.0, 7.0), 2.0).unwrap();
        let (s_out_pts, s_out_arcs) =
            offset_profile_loop(&s_pts, &s_arcs, 1.0).expect("slot outward");
        let s_out_prof = profile_from(&s_out_pts, &s_out_arcs);
        let expected_s_out = 10.0 * 6.0 + std::f64::consts::PI * 9.0;
        assert!((s_out_prof.area() - expected_s_out).abs() < 1e-9);

        let (s_in_pts, s_in_arcs) =
            offset_profile_loop(&s_pts, &s_arcs, -1.5).expect("slot inward");
        let s_in_prof = profile_from(&s_in_pts, &s_in_arcs);
        let expected_s_in = 10.0 * 1.0 + std::f64::consts::PI * 0.25;
        assert!((s_in_prof.area() - expected_s_in).abs() < 1e-9);

        // Collapsing slot radius (< 0.05) refuses cleanly
        assert!(offset_profile_loop(&s_pts, &s_arcs, -1.96).is_err());

        // Zero / non-finite / unclosed negative controls
        assert!(offset_profile_loop(&rect, &[], 0.0).is_err());
        assert!(offset_profile_loop(&rect, &[], f64::NAN).is_err());
        assert!(offset_profile_loop(&rect[..2], &[], 1.0).is_err());
    }

    #[test]
    fn offset_profile_loop_refuses_self_crossing_non_convex_inward_offset() {
        // L-shape with arm width 2.0: inward offset of -1.5 overlaps and self-crosses.
        let l_shape = vec![
            Point2::new(0.0, 0.0),
            Point2::new(10.0, 0.0),
            Point2::new(10.0, 2.0),
            Point2::new(2.0, 2.0),
            Point2::new(2.0, 10.0),
            Point2::new(0.0, 10.0),
        ];
        assert!(offset_profile_loop(&l_shape, &[], -1.5).is_err());
        let (out_pts, _) = offset_profile_loop(&l_shape, &[], 1.0).expect("L outward");
        profile_from(&out_pts, &[]);
    }

    #[test]
    fn horizontal_vertical_equal_distance_and_concentric_converge() {
        // 1. Horizontal + Vertical + Distance on a skew quad -> rectangle
        let mut pts = vec![
            Point2::new(0.0, 0.0),
            Point2::new(7.0, 2.0),
            Point2::new(9.0, 6.0),
            Point2::new(-1.0, 4.0),
        ];
        let mut arcs = Vec::new();
        let constraints = vec![
            SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
            SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
            SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
            SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
            SketchConstraint::new(ConstraintKind::Distance {
                a: 0,
                b: 1,
                value: 10.0,
            }),
            SketchConstraint::new(ConstraintKind::Equal { a: 0, b: 1 }),
        ];
        let report = solve_constraints(&mut pts, &mut arcs, &constraints, &[0], None);
        assert!(
            report.residual < 1e-6,
            "expected < 1e-6 residual, got {}",
            report.residual
        );
        assert!((pts[0].distance(pts[1]) - 10.0).abs() < 1e-6);
        assert!((pts[1].distance(pts[2]) - 10.0).abs() < 1e-6);
        assert!((pts[0].y - pts[1].y).abs() < 1e-6);
        assert!((pts[1].x - pts[2].x).abs() < 1e-6);

        // 2. Concentric (SketchArc + ProjectedCircle) + Equal arc radii
        let (mut c_pts, mut c_arcs) = circle_fixture(Point2::new(0.0, 0.0), 2.5);
        let proj_center = Point2::new(5.0, -3.0);
        let c_constraints = vec![SketchConstraint::new(ConstraintKind::Concentric {
            a: 0,
            b: ArcTarget::ProjectedCircle {
                index: 0,
                center: proj_center,
            },
        })];
        let c_report = solve_constraints(&mut c_pts, &mut c_arcs, &c_constraints, &[], None);
        assert!(c_report.residual < 1e-6);
        let (c0, r0) = arc_circle(0, &c_pts, &c_arcs).unwrap();
        let (c1, r1) = arc_circle(1, &c_pts, &c_arcs).unwrap();
        assert!(c0.distance(proj_center) < 1e-6);
        assert!(c1.distance(proj_center) < 1e-6);
        assert!((r0 - 2.5).abs() < 1e-6);
        assert!((r1 - 2.5).abs() < 1e-6);

        // 3. Concentric + Equal between two slot arc ends (segments 1 and 3)
        let (mut s_pts, mut s_arcs) =
            slot_profile(Point2::new(0.0, 0.0), Point2::new(8.0, 0.0), 1.5).unwrap();
        // Perturb arc 3 radius/center slightly
        s_pts[3].y += 1.0;
        s_pts[0].y -= 1.0;
        s_arcs[1].1.x -= 1.0;
        let s_constraints = vec![
            SketchConstraint::new(ConstraintKind::Concentric {
                a: 1,
                b: ArcTarget::SketchArc(3),
            }),
            SketchConstraint::new(ConstraintKind::Equal { a: 1, b: 3 }),
        ];
        let s_report = solve_constraints(&mut s_pts, &mut s_arcs, &s_constraints, &[], None);
        assert!(s_report.residual < 1e-6);
        let (ca, ra) = arc_circle(1, &s_pts, &s_arcs).unwrap();
        let (cb, rb) = arc_circle(3, &s_pts, &s_arcs).unwrap();
        assert!(ca.distance(cb) < 1e-6);
        assert!((ra - rb).abs() < 1e-6);
    }

    #[test]
    fn conflicting_constraints_report_over_constrained_with_finite_coords() {
        let mut pts = vec![Point2::new(0.0, 0.0), Point2::new(6.0, 2.0)];
        let mut arcs = Vec::new();
        let constraints = vec![
            SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
            SketchConstraint::new(ConstraintKind::Vertical { segment: 0 }),
            SketchConstraint::new(ConstraintKind::Distance {
                a: 0,
                b: 1,
                value: 10.0,
            }),
        ];
        let report = solve_constraints(&mut pts, &mut arcs, &constraints, &[0], None);
        assert_eq!(report.status, ConstraintStatus::OverConstrained);
        assert!(report.residual > 1e-3);
        assert!(all_finite(&pts, &arcs));
        assert!(report.residual.is_finite());
    }

    #[test]
    fn anchored_hv_distance_rectangle_has_zero_dof_and_is_fully_constrained() {
        let mut pts = center_rect_points(Point2::new(5.0, 3.0), 5.0, 3.0).unwrap();
        let mut arcs = Vec::new();
        let constraints = vec![
            SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
            SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
            SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
            SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
            SketchConstraint::new(ConstraintKind::Distance {
                a: 0,
                b: 1,
                value: 10.0,
            }),
            SketchConstraint::new(ConstraintKind::Distance {
                a: 1,
                b: 2,
                value: 6.0,
            }),
        ];
        let report = solve_constraints(&mut pts, &mut arcs, &constraints, &[0], None);
        assert_eq!(report.dof, 0);
        assert_eq!(report.status, ConstraintStatus::FullyConstrained);
        assert!(report.residual < 1e-6);

        // Dropping one Distance leaves 1 DOF (UnderConstrained(1)).
        let partial = solve_constraints(&mut pts, &mut arcs, &constraints[..5], &[0], None);
        assert_eq!(partial.dof, 1);
        assert_eq!(partial.status, ConstraintStatus::UnderConstrained(1));
    }

    #[test]
    fn validation_glyphs_and_anchors_cover_valid_and_invalid_inputs() {
        let (s_pts, s_arcs) =
            slot_profile(Point2::new(0.0, 0.0), Point2::new(6.0, 0.0), 2.0).unwrap();
        let proj = vec![Point2::new(10.0, 10.0)];

        // Valid constraints + glyph labels + anchors
        let h = SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 });
        let v = SketchConstraint::new(ConstraintKind::Vertical { segment: 1 });
        let eq = SketchConstraint::new(ConstraintKind::Equal { a: 0, b: 2 });
        let conc = SketchConstraint::new(ConstraintKind::Concentric {
            a: 1,
            b: ArcTarget::ProjectedCircle {
                index: 0,
                center: proj[0],
            },
        });
        let dist = SketchConstraint::new(ConstraintKind::Distance {
            a: 0,
            b: 1,
            value: 6.0,
        });

        for c in [h, v, eq, conc, dist] {
            assert!(validate_constraint(c.kind, &s_pts, &s_arcs, &proj).is_ok());
            assert!(c.anchor_point(&s_pts, &s_arcs).is_some());
        }
        assert_eq!(h.glyph_label(), "H");
        assert_eq!(v.glyph_label(), "V");
        assert_eq!(eq.glyph_label(), "=");
        assert_eq!(conc.glyph_label(), "◎");
        assert_eq!(dist.glyph_label(), "6.0");

        // Invalid refusals
        assert!(
            validate_constraint(
                ConstraintKind::Horizontal { segment: 9 },
                &s_pts,
                &s_arcs,
                &proj
            )
            .is_err()
        );
        assert!(
            validate_constraint(ConstraintKind::Equal { a: 0, b: 0 }, &s_pts, &s_arcs, &proj)
                .is_err()
        );
        assert!(
            validate_constraint(ConstraintKind::Equal { a: 0, b: 1 }, &s_pts, &s_arcs, &proj)
                .is_err()
        );
        assert!(
            validate_constraint(
                ConstraintKind::Concentric {
                    a: 0,
                    b: ArcTarget::SketchArc(1),
                },
                &s_pts,
                &s_arcs,
                &proj
            )
            .is_err()
        );
        assert!(
            validate_constraint(
                ConstraintKind::Concentric {
                    a: 1,
                    b: ArcTarget::SketchArc(1),
                },
                &s_pts,
                &s_arcs,
                &proj
            )
            .is_err()
        );
        assert!(
            validate_constraint(
                ConstraintKind::Concentric {
                    a: 1,
                    b: ArcTarget::ProjectedCircle {
                        index: 2,
                        center: proj[0],
                    },
                },
                &s_pts,
                &s_arcs,
                &proj
            )
            .is_err()
        );
        assert!(
            validate_constraint(
                ConstraintKind::Distance {
                    a: 0,
                    b: 0,
                    value: 5.0,
                },
                &s_pts,
                &s_arcs,
                &proj
            )
            .is_err()
        );
        assert!(
            validate_constraint(
                ConstraintKind::Distance {
                    a: 0,
                    b: 1,
                    value: 0.0,
                },
                &s_pts,
                &s_arcs,
                &proj
            )
            .is_err()
        );
        assert!(
            validate_constraint(
                ConstraintKind::Distance {
                    a: 0,
                    b: 1,
                    value: f64::NAN,
                },
                &s_pts,
                &s_arcs,
                &proj
            )
            .is_err()
        );
    }

    #[test]
    fn pinned_drag_and_cw_or_arch_offset_and_nan_input_behave_cleanly() {
        // Pinned vertex drag preserves anchor and snaps back onto Distance + H/V rectangle.
        let mut pts = center_rect_points(Point2::new(5.0, 3.0), 5.0, 3.0).unwrap();
        let mut arcs = Vec::new();
        let constraints = vec![
            SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
            SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
            SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
            SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
            SketchConstraint::new(ConstraintKind::Distance {
                a: 0,
                b: 1,
                value: 10.0,
            }),
            SketchConstraint::new(ConstraintKind::Distance {
                a: 1,
                b: 2,
                value: 6.0,
            }),
        ];
        // Simulate dragging vertex 2 away from (10, 6)
        pts[2] = Point2::new(14.0, 9.0);
        let report = solve_constraints(&mut pts, &mut arcs, &constraints, &[0], Some(2));
        assert_eq!(report.status, ConstraintStatus::FullyConstrained);
        assert!(report.residual < 1e-6);
        assert_eq!(pts[0], Point2::new(0.0, 0.0));
        assert!(pts[2].distance(Point2::new(10.0, 6.0)) < 1e-6);

        // Clockwise rectangle offset normalizes orientation and expands outward cleanly.
        let cw_rect = vec![
            Point2::new(0.0, 0.0),
            Point2::new(0.0, 4.0),
            Point2::new(4.0, 4.0),
            Point2::new(4.0, 0.0),
        ];
        let (cw_out_pts, cw_out_arcs) =
            offset_profile_loop(&cw_rect, &[], 1.0).expect("cw rect outward offset");
        let cw_prof = profile_from(&cw_out_pts, &cw_out_arcs);
        assert!((cw_prof.area() - 36.0).abs() < 1e-9);

        // Incomplete 2-point + 1-arc contour refuses as unclosed per spec (`points.len() < 3 && arcs.len() < 2`).
        assert!(
            offset_profile_loop(
                &[Point2::new(0.0, 0.0), Point2::new(4.0, 0.0)],
                &[(1, Point2::new(2.0, 1.0))],
                1.0
            )
            .is_err()
        );

        // Non-tangent 3-point line+arc contour offset preserves valid profile.
        let arch_pts = vec![
            Point2::new(0.0, 0.0),
            Point2::new(4.0, 0.0),
            Point2::new(4.0, 2.0),
        ];
        let arch_arcs = vec![(2, Point2::new(1.5, 2.0))];
        let (arch_out_pts, arch_out_arcs) =
            offset_profile_loop(&arch_pts, &arch_arcs, 1.0).expect("arch outward offset");
        profile_from(&arch_out_pts, &arch_out_arcs);

        // NaN coordinate input is sanitized and reported OverConstrained without panic.
        let mut bad_pts = vec![Point2::new(f64::NAN, 0.0), Point2::new(5.0, 0.0)];
        let mut bad_arcs = Vec::new();
        let bad_report = solve_constraints(&mut bad_pts, &mut bad_arcs, &[], &[], None);
        assert_eq!(bad_report.status, ConstraintStatus::OverConstrained);
        assert!(all_finite(&bad_pts, &bad_arcs));
    }

    #[test]
    fn tagged_json_serde_and_schema_round_trip_for_all_nine_constraints() {
        let cases = [
            (
                SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
                serde_json::json!({"kind":"horizontal","segment":0}),
            ),
            (
                SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
                serde_json::json!({"kind":"vertical","segment":1}),
            ),
            (
                SketchConstraint::new(ConstraintKind::Equal { a: 0, b: 2 }),
                serde_json::json!({"kind":"equal","a":0,"b":2}),
            ),
            (
                SketchConstraint::new(ConstraintKind::Concentric {
                    a: 1,
                    b: ArcTarget::SketchArc(3),
                }),
                serde_json::json!({"kind":"concentric","a":1,"b":{"sketch_arc":3}}),
            ),
            (
                SketchConstraint::new(ConstraintKind::Concentric {
                    a: 1,
                    b: ArcTarget::ProjectedCircle {
                        index: 0,
                        center: Point2::new(5.0, -3.0),
                    },
                }),
                serde_json::json!({"kind":"concentric","a":1,"b":{"projected_circle":{"index":0,"center":{"x":5.0,"y":-3.0}}}}),
            ),
            (
                SketchConstraint::new(ConstraintKind::Distance {
                    a: 0,
                    b: 1,
                    value: 40.0,
                }),
                serde_json::json!({"kind":"distance","a":0,"b":1,"value":40.0}),
            ),
            (
                SketchConstraint::new(ConstraintKind::Parallel { a: 0, b: 2 }),
                serde_json::json!({"kind":"parallel","a":0,"b":2}),
            ),
            (
                SketchConstraint::new(ConstraintKind::Perpendicular { a: 0, b: 1 }),
                serde_json::json!({"kind":"perpendicular","a":0,"b":1}),
            ),
            (
                SketchConstraint::new(ConstraintKind::Fixed {
                    vertex: 0,
                    x: 0.0,
                    y: 0.0,
                }),
                serde_json::json!({"kind":"fixed","vertex":0,"x":0.0,"y":0.0}),
            ),
            (
                SketchConstraint::new(ConstraintKind::Tangent { line: 0, arc: 1 }),
                serde_json::json!({"kind":"tangent","line":0,"arc":1}),
            ),
        ];

        for (constraint, expected_json) in cases {
            let actual_json = serde_json::to_value(constraint).expect("serialize");
            assert_eq!(actual_json, expected_json);
            let decoded: SketchConstraint =
                serde_json::from_value(actual_json).expect("deserialize");
            assert_eq!(decoded, constraint);
        }

        // Unknown field is rejected cleanly.
        assert!(
            serde_json::from_value::<SketchConstraint>(
                serde_json::json!({"kind":"horizontal","segment":0,"bogus":true})
            )
            .is_err()
        );
        let schema = serde_json::to_value(schemars::schema_for!(SketchConstraint))
            .expect("schema serializes");
        assert!(schema.is_object());
    }

    #[test]
    fn unpinned_hv_rect_retains_two_dof_and_fixed_reaches_fully_constrained() {
        let mut pts = center_rect_points(Point2::new(5.0, 3.0), 5.0, 3.0).unwrap();
        let mut arcs = Vec::new();
        let base_constraints = vec![
            SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
            SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
            SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
            SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
            SketchConstraint::new(ConstraintKind::Distance {
                a: 0,
                b: 1,
                value: 10.0,
            }),
            SketchConstraint::new(ConstraintKind::Distance {
                a: 1,
                b: 2,
                value: 6.0,
            }),
        ];

        // Without anchored_vertices or Fixed, rigid translation retains 2 DOF.
        let unpinned = solve_constraints(&mut pts, &mut arcs, &base_constraints, &[], None);
        assert_eq!(unpinned.dof, 2);
        assert_eq!(unpinned.status, ConstraintStatus::UnderConstrained(2));
        assert!(unpinned.residual < 1e-6);

        // Adding Fixed on vertex 0 pins translation -> 0 DOF / FullyConstrained, even when dragged.
        let mut pinned_constraints = base_constraints;
        pinned_constraints.push(SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 2.0,
            y: -1.0,
        }));
        pts[0] = Point2::new(9.0, 4.0);
        let pinned_report =
            solve_constraints(&mut pts, &mut arcs, &pinned_constraints, &[], Some(0));
        assert_eq!(pinned_report.dof, 0);
        assert_eq!(pinned_report.status, ConstraintStatus::FullyConstrained);
        assert!(pinned_report.residual < 1e-6);
        assert!(pts[0].distance(Point2::new(2.0, -1.0)) < 1e-6);
        assert!(pts[2].distance(Point2::new(12.0, 5.0)) < 1e-6);

        // Deduplicating Fixed against anchored_vertices preserves exact 0 DOF.
        let dedup_report = solve_constraints(&mut pts, &mut arcs, &pinned_constraints, &[0], None);
        assert_eq!(dedup_report.dof, 0);
        assert_eq!(dedup_report.status, ConstraintStatus::FullyConstrained);
    }

    #[test]
    fn parallel_perpendicular_tangent_and_fixed_conflicts_solve_and_detect_overconstrained() {
        // 1. Parallel + Perpendicular + Fixed + Distance on skewed quad -> exact 12x5 rect.
        let mut pts = vec![
            Point2::new(1.0, 1.0),
            Point2::new(11.0, 2.5),
            Point2::new(13.0, 7.0),
            Point2::new(-1.0, 6.0),
        ];
        let mut arcs = Vec::new();
        let pp_constraints = vec![
            SketchConstraint::new(ConstraintKind::Fixed {
                vertex: 0,
                x: 0.0,
                y: 0.0,
            }),
            SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
            SketchConstraint::new(ConstraintKind::Parallel { a: 0, b: 2 }),
            SketchConstraint::new(ConstraintKind::Perpendicular { a: 0, b: 1 }),
            SketchConstraint::new(ConstraintKind::Perpendicular { a: 2, b: 3 }),
            SketchConstraint::new(ConstraintKind::Distance {
                a: 0,
                b: 1,
                value: 12.0,
            }),
            SketchConstraint::new(ConstraintKind::Distance {
                a: 1,
                b: 2,
                value: 5.0,
            }),
        ];
        let report = solve_constraints(&mut pts, &mut arcs, &pp_constraints, &[], None);
        assert_eq!(report.status, ConstraintStatus::FullyConstrained);
        assert_eq!(report.dof, 0);
        assert!(
            report.residual < 1e-6,
            "expected < 1e-6, got {}",
            report.residual
        );
        assert!(pts[2].distance(Point2::new(12.0, 5.0)) < 1e-6);

        // 2. Conflicting Parallel + Perpendicular reports OverConstrained with finite coords.
        let conflict_pp = vec![
            SketchConstraint::new(ConstraintKind::Parallel { a: 0, b: 1 }),
            SketchConstraint::new(ConstraintKind::Perpendicular { a: 0, b: 1 }),
        ];
        let conflict_report = solve_constraints(&mut pts, &mut arcs, &conflict_pp, &[], None);
        assert_eq!(conflict_report.status, ConstraintStatus::OverConstrained);
        assert!(all_finite(&pts, &arcs));

        // 3. Conflicting Fixed constraints report OverConstrained with finite coords.
        let mut fixed_pts = vec![Point2::new(0.0, 0.0), Point2::new(10.0, 0.0)];
        let mut fixed_arcs = Vec::new();
        let fixed_conflict = vec![
            SketchConstraint::new(ConstraintKind::Fixed {
                vertex: 0,
                x: 0.0,
                y: 0.0,
            }),
            SketchConstraint::new(ConstraintKind::Fixed {
                vertex: 1,
                x: 5.0,
                y: 0.0,
            }),
            SketchConstraint::new(ConstraintKind::Distance {
                a: 0,
                b: 1,
                value: 10.0,
            }),
        ];
        let fixed_report =
            solve_constraints(&mut fixed_pts, &mut fixed_arcs, &fixed_conflict, &[], None);
        assert_eq!(fixed_report.status, ConstraintStatus::OverConstrained);
        assert!(all_finite(&fixed_pts, &fixed_arcs));

        // 4. Tangent on line + arc converges < 1e-6 (adjacent and non-adjacent).
        let mut t_pts = vec![
            Point2::new(0.0, 0.0),
            Point2::new(6.0, 0.8),
            Point2::new(6.0, 4.0),
            Point2::new(0.0, 4.0),
        ];
        let mut t_arcs = vec![(1, Point2::new(8.0, 2.0))];
        let t_constraints = vec![
            SketchConstraint::new(ConstraintKind::Fixed {
                vertex: 0,
                x: 0.0,
                y: 0.0,
            }),
            SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
            SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
            SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
            SketchConstraint::new(ConstraintKind::Tangent { line: 0, arc: 1 }),
        ];
        let t_report = solve_constraints(&mut t_pts, &mut t_arcs, &t_constraints, &[], None);
        assert!(
            t_report.residual < 1e-6,
            "tangent must converge < 1e-6, got {}",
            t_report.residual
        );
        assert!(
            point_to_line_signed_clearance(1, 0, &t_pts, &t_arcs)
                .unwrap()
                .abs()
                < 1e-6
        );

        // Over-constrained Tangent when arc endpoints and line are fixed too far apart.
        let mut bad_t_pts = vec![
            Point2::new(0.0, 0.0),
            Point2::new(6.0, 0.0),
            Point2::new(6.0, 6.0),
            Point2::new(0.0, 6.0),
        ];
        let mut bad_t_arcs = vec![(1, Point2::new(7.0, 4.0))];
        let bad_t_constraints = vec![
            SketchConstraint::new(ConstraintKind::Fixed {
                vertex: 0,
                x: 0.0,
                y: 0.0,
            }),
            SketchConstraint::new(ConstraintKind::Fixed {
                vertex: 1,
                x: 6.0,
                y: 2.0,
            }),
            SketchConstraint::new(ConstraintKind::Fixed {
                vertex: 2,
                x: 6.0,
                y: 6.0,
            }),
            SketchConstraint::new(ConstraintKind::Tangent { line: 0, arc: 1 }),
            SketchConstraint::new(ConstraintKind::Radius { arc: 1, value: 8.0 }),
        ];
        let bad_t_report = solve_constraints(
            &mut bad_t_pts,
            &mut bad_t_arcs,
            &bad_t_constraints,
            &[],
            None,
        );
        assert_eq!(bad_t_report.status, ConstraintStatus::OverConstrained);
        assert!(all_finite(&bad_t_pts, &bad_t_arcs));
    }

    #[test]
    fn wave13_validation_glyphs_anchors_and_persisted_projected_circle() {
        let (s_pts, s_arcs) =
            slot_profile(Point2::new(0.0, 0.0), Point2::new(6.0, 0.0), 2.0).unwrap();
        let proj = vec![Point2::new(10.0, 10.0)];

        let par = SketchConstraint::new(ConstraintKind::Parallel { a: 0, b: 2 });
        let perp_adj = SketchConstraint::new(ConstraintKind::Perpendicular { a: 0, b: 2 });
        let fix = SketchConstraint::new(ConstraintKind::Fixed {
            vertex: 0,
            x: 0.0,
            y: -2.0,
        });
        let tan = SketchConstraint::new(ConstraintKind::Tangent { line: 0, arc: 1 });

        assert_eq!(par.glyph_label(), "∥");
        assert_eq!(perp_adj.glyph_label(), "⊥");
        assert_eq!(fix.glyph_label(), "Fix");
        assert_eq!(tan.glyph_label(), "T");

        // Parallel anchor = midpoint of segment `a`
        assert_eq!(
            par.anchor_point(&s_pts, &s_arcs),
            Some(s_pts[0].midpoint(s_pts[1]))
        );
        // Fixed anchor = vertex 0
        assert_eq!(fix.anchor_point(&s_pts, &s_arcs), Some(s_pts[0]));
        // Adjacent Tangent anchor = shared vertex 1
        assert_eq!(tan.anchor_point(&s_pts, &s_arcs), Some(s_pts[1]));
        // Non-adjacent Tangent anchor = foot of perpendicular from arc 3 centre onto line 0
        let non_adj_tan = SketchConstraint::new(ConstraintKind::Tangent { line: 0, arc: 3 });
        let non_adj_anchor = non_adj_tan
            .anchor_point(&s_pts, &s_arcs)
            .expect("non-adjacent tangent anchor");
        assert!(non_adj_anchor.distance(Point2::new(0.0, -2.0)) < 1e-6);

        // Adjacent Perpendicular anchor = shared vertex
        let rect = center_rect_points(Point2::new(0.0, 0.0), 3.0, 2.0).unwrap();
        let adj_perp = SketchConstraint::new(ConstraintKind::Perpendicular { a: 0, b: 1 });
        assert_eq!(adj_perp.anchor_point(&rect, &[]), Some(rect[1]));
        let non_adj_perp = SketchConstraint::new(ConstraintKind::Perpendicular { a: 0, b: 2 });
        assert_eq!(
            non_adj_perp.anchor_point(&rect, &[]),
            Some(rect[0].midpoint(rect[1]))
        );

        // Persisted validation skips `projected_circles.len()` check while validating center finiteness.
        let conc_proj = ConstraintKind::Concentric {
            a: 1,
            b: ArcTarget::ProjectedCircle {
                index: 5,
                center: Point2::new(1.0, 2.0),
            },
        };
        assert!(validate_constraint(conc_proj, &s_pts, &s_arcs, &proj).is_err());
        assert!(validate_persisted_constraint(conc_proj, &s_pts, &s_arcs).is_ok());

        // Refusals for new variants.
        for bad in [
            ConstraintKind::Parallel { a: 0, b: 0 },
            ConstraintKind::Parallel { a: 0, b: 1 },
            ConstraintKind::Parallel { a: 0, b: 9 },
            ConstraintKind::Perpendicular { a: 2, b: 2 },
            ConstraintKind::Perpendicular { a: 0, b: 3 },
            ConstraintKind::Fixed {
                vertex: 9,
                x: 0.0,
                y: 0.0,
            },
            ConstraintKind::Fixed {
                vertex: 0,
                x: f64::NAN,
                y: 0.0,
            },
            ConstraintKind::Tangent { line: 0, arc: 0 },
            ConstraintKind::Tangent { line: 1, arc: 3 },
            ConstraintKind::Tangent { line: 0, arc: 2 },
            ConstraintKind::Tangent { line: 0, arc: 9 },
        ] {
            assert!(
                validate_constraint(bad, &s_pts, &s_arcs, &proj).is_err(),
                "expected refusal for {bad:?}"
            );
            assert!(
                validate_persisted_constraint(bad, &s_pts, &s_arcs).is_err(),
                "expected persisted refusal for {bad:?}"
            );
        }
    }
}
