//! Pure 2D sketch geometry builders (`center_rect_points`, `slot_profile`),
//! closed-loop parallel offset (`offset_profile_loop`), 2D sketch patterns, and
//! 2D geometric constraints solved through [`cadio_kernel::constraint::SketchSystem2`]
//! with Jacobian-rank and DOF reporting.

use cadio_kernel::constraint::ConstraintStatus as KernelConstraintStatus;
use cadio_model::{Point2, Profile, Segment, Turn};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub(crate) mod profile;
pub(crate) use profile::{input_separator, segments_from_loop};

const MIN_EXTENT: f64 = 0.05;
const MIN_OFFSET_DISTANCE: f64 = 1e-6;
const EARLY_STOP_TOL: f64 = 1e-8;
const RESIDUAL_TOL: f64 = 1e-6;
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
    Coincident { a: usize, b: usize },
    Angle { a: usize, b: usize, value: f64 },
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
            ConstraintKind::Coincident { .. } => "●".to_owned(),
            ConstraintKind::Angle { value, .. } => format!("{value:.1}°"),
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
            ConstraintKind::Coincident { a, b } => {
                let pa = *points.get(a)?;
                let pb = *points.get(b)?;
                if !point_is_finite(pa) || !point_is_finite(pb) {
                    return None;
                }
                Some(pa.midpoint(pb))
            }
            ConstraintKind::Angle { a, b, .. } => {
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
        }
    }
}

/// Solver outcome classifying remaining degrees of freedom vs. redundancy and conflicts.
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConstraintStatus {
    UnderConstrained(usize),
    FullyConstrained,
    OverConstrained,
    Inconsistent,
}

impl ConstraintStatus {
    /// Returns `true` when the constraint system is over-constrained or inconsistent.
    pub fn is_conflict(self) -> bool {
        matches!(self, Self::OverConstrained | Self::Inconsistent)
    }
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
    /// Indices of redundant constraints when the system is over-constrained (consistent but
    /// rank-deficient in its constraint rows).
    #[serde(default)]
    pub redundant_constraints: Vec<usize>,
    /// Draft indices for highlighting. Kernel indices remain unchanged on the wire.
    #[serde(skip)]
    pub(crate) conflict_sources: Vec<usize>,
}

/// Canonical snake_case status label for [`ConstraintStatus`].
pub fn constraint_status_label(status: ConstraintStatus) -> &'static str {
    match status {
        ConstraintStatus::UnderConstrained(_) => "under_constrained",
        ConstraintStatus::FullyConstrained => "well_constrained",
        ConstraintStatus::OverConstrained => "over_constrained",
        ConstraintStatus::Inconsistent => "inconsistent",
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

mod offset;
mod ops;
mod project;
mod solver;
mod validate;

pub use offset::{center_rect_points, offset_profile_loop, slot_profile};
pub use ops::{
    ProjectedReference, mirror_points_across_line, pattern_points_circular, pattern_points_linear,
    project_3d_circle_to_sketch, project_3d_line_to_sketch, trim_segment_at_intersections,
};
pub use solver::{solve_constraints, solve_constraints_with_options, solve_mixed_system2};
pub use validate::{validate_constraint, validate_persisted_constraint};

#[cfg(test)]
mod tests;
