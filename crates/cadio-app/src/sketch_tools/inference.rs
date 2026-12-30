//! Accept only inferred constraints that keep the contour solvable without over-constraining.
use super::{
    clean_sketch_zero,
    constraints::{Contour, same_constraint_target},
    snap::{InferredSnapTarget, arc_tangent_at_end},
};
use crate::session::sketch_constraints::{
    self, ArcTarget, ConstraintKind, ConstraintStatus, SketchConstraint,
};
use cadio_model::Point2;

const CLOSING_ANGLE_TOL_SIN: f64 = 0.061; // ~3.5°

pub(crate) fn status_text(status: ConstraintStatus) -> String {
    match status {
        ConstraintStatus::Inconsistent => "Inconsistent".to_owned(),
        ConstraintStatus::OverConstrained => "Over-constrained".to_owned(),
        ConstraintStatus::FullyConstrained => "Fully constrained".to_owned(),
        ConstraintStatus::UnderConstrained(dof) => format!("Under-constrained ({dof} DOF)"),
    }
}

pub(crate) struct Inference<'a> {
    pub points: &'a [Point2],
    pub arcs: &'a [(usize, Point2)],
    pub projected_circles: &'a [Point2],
    pub projected_vertices: Vec<usize>,
    pub constraints: Vec<SketchConstraint>,
    pub auto_constrain: bool,
}

impl Inference<'_> {
    fn segment_endpoints(&self, s: usize) -> Option<(usize, usize)> {
        Contour {
            points: self.points,
            arcs: self.arcs,
            projected_circles: self.projected_circles,
            selected_segments: &[],
        }
        .segment_endpoints(s)
    }

    fn is_vertex_fixed(&self, vertex: usize) -> bool {
        self.projected_vertices.contains(&vertex)
            || self
                .constraints
                .iter()
                .any(|c| matches!(c.kind, ConstraintKind::Fixed { vertex: v, .. } if v == vertex))
    }

    fn has_axis_constraint(&self, segment: usize) -> bool {
        self.constraints.iter().any(|c| {
            matches!(
                c.kind,
                ConstraintKind::Horizontal { segment: s } | ConstraintKind::Vertical { segment: s }
                    if s == segment
            )
        })
    }

    fn has_orientation_pair(&self, a: usize, b: usize) -> bool {
        self.constraints.iter().any(|c| match c.kind {
            ConstraintKind::Parallel { a: x, b: y }
            | ConstraintKind::Perpendicular { a: x, b: y } => {
                (x == a && y == b) || (x == b && y == a)
            }
            _ => false,
        })
    }

    fn activates_new_arc(&self, kind: ConstraintKind) -> bool {
        let arc_referenced = |seg: usize| {
            self.constraints.iter().any(|c| match c.kind {
                ConstraintKind::Equal { a, b } => a == seg || b == seg,
                ConstraintKind::Concentric { a, b } => {
                    a == seg || matches!(b, ArcTarget::SketchArc(x) if x == seg)
                }
                ConstraintKind::Tangent { arc, .. } | ConstraintKind::Radius { arc, .. } => {
                    arc == seg
                }
                _ => false,
            })
        };
        match kind {
            ConstraintKind::Tangent { arc, .. } | ConstraintKind::Radius { arc, .. } => {
                !arc_referenced(arc)
            }
            ConstraintKind::Concentric { a, b } => {
                !arc_referenced(a)
                    || matches!(b, ArcTarget::SketchArc(b_idx) if !arc_referenced(b_idx))
            }
            ConstraintKind::Equal { a, b } => {
                self.arcs.iter().any(|(s, _)| *s == a || *s == b)
                    && (!arc_referenced(a) || !arc_referenced(b))
            }
            _ => false,
        }
    }

    /// Push an inferred constraint only when it is valid, non-duplicate, increases Jacobian rank,
    /// strictly reduces DOF (for non-arc-activating constraints), and leaves the system free of
    /// over-constraints and conflicts.
    pub(crate) fn try_push_auto_constraint(&mut self, kind: ConstraintKind) -> bool {
        if !self.auto_constrain {
            return false;
        }
        if sketch_constraints::validate_constraint(
            kind,
            self.points,
            self.arcs,
            self.projected_circles,
        )
        .is_err()
        {
            return false;
        }
        if self
            .constraints
            .iter()
            .any(|c| same_constraint_target(c.kind, kind))
        {
            return false;
        }
        match kind {
            ConstraintKind::Horizontal { segment } | ConstraintKind::Vertical { segment } => {
                if self.has_axis_constraint(segment) {
                    return false;
                }
                if let Some((a, b)) = self.segment_endpoints(segment)
                    && self.is_vertex_fixed(a)
                    && self.is_vertex_fixed(b)
                {
                    return false;
                }
            }
            ConstraintKind::Parallel { a, b } | ConstraintKind::Perpendicular { a, b }
                if self.has_orientation_pair(a, b)
                    || (self.has_axis_constraint(a) && self.has_axis_constraint(b)) =>
            {
                return false;
            }
            ConstraintKind::Fixed { vertex, .. } if self.is_vertex_fixed(vertex) => {
                return false;
            }
            _ => {}
        }

        let activates_arc = self.activates_new_arc(kind);
        let mut before_pts = self.points.to_vec();
        let mut before_arcs = self.arcs.to_vec();
        let before = sketch_constraints::solve_constraints(
            &mut before_pts,
            &mut before_arcs,
            &self.constraints,
            &self.projected_vertices,
            None,
        );
        if before.status.is_conflict() {
            return false;
        }
        if !activates_arc && before.dof == 0 {
            return false;
        }

        self.constraints.push(SketchConstraint::new(kind));
        let mut trial_pts = self.points.to_vec();
        let mut trial_arcs = self.arcs.to_vec();
        let report = sketch_constraints::solve_constraints(
            &mut trial_pts,
            &mut trial_arcs,
            &self.constraints,
            &self.projected_vertices,
            None,
        );
        let rank_stalled = report.rank <= before.rank;
        let dof_not_reduced = !activates_arc && report.dof >= before.dof;
        if report.status.is_conflict()
            || !report.redundant_constraints.is_empty()
            || rank_stalled
            || dof_not_reduced
        {
            self.constraints.pop();
            return false;
        }
        true
    }

    pub(crate) fn apply_inferred_snap_constraints(
        &mut self,
        prev_idx: Option<usize>,
        new_idx: usize,
        target: Option<InferredSnapTarget>,
    ) {
        if !self.auto_constrain {
            return;
        }
        let Some(target) = target else {
            return;
        };
        match target {
            InferredSnapTarget::Origin => {
                if new_idx < self.points.len() && !self.projected_vertices.contains(&new_idx) {
                    self.try_push_auto_constraint(ConstraintKind::Fixed {
                        vertex: new_idx,
                        x: 0.0,
                        y: 0.0,
                    });
                }
            }
            InferredSnapTarget::Horizontal => {
                if let Some(seg) = prev_idx {
                    self.try_push_auto_constraint(ConstraintKind::Horizontal { segment: seg });
                }
            }
            InferredSnapTarget::Vertical => {
                if let Some(seg) = prev_idx {
                    self.try_push_auto_constraint(ConstraintKind::Vertical { segment: seg });
                }
            }
            InferredSnapTarget::Parallel { ref_segment } => {
                if let Some(seg) = prev_idx {
                    self.try_push_auto_constraint(ConstraintKind::Parallel {
                        a: ref_segment,
                        b: seg,
                    });
                }
            }
            InferredSnapTarget::Perpendicular { ref_segment } => {
                if let Some(seg) = prev_idx {
                    self.try_push_auto_constraint(ConstraintKind::Perpendicular {
                        a: ref_segment,
                        b: seg,
                    });
                }
            }
            InferredSnapTarget::Tangent { arc_segment } => {
                if let Some(seg) = prev_idx {
                    self.try_push_auto_constraint(ConstraintKind::Tangent {
                        line: seg,
                        arc: arc_segment,
                    });
                }
            }
            InferredSnapTarget::TangentLine { line_segment } => {
                if let Some(arc_seg) = prev_idx {
                    self.try_push_auto_constraint(ConstraintKind::Tangent {
                        line: line_segment,
                        arc: arc_seg,
                    });
                }
            }
            InferredSnapTarget::ConcentricProjected { index, center } => {
                if let Some(arc_seg) = prev_idx {
                    self.try_push_auto_constraint(ConstraintKind::Concentric {
                        a: arc_seg,
                        b: ArcTarget::ProjectedCircle {
                            index,
                            center: Point2::new(
                                clean_sketch_zero(center.x),
                                clean_sketch_zero(center.y),
                            ),
                        },
                    });
                }
            }
            InferredSnapTarget::ConcentricArc { arc_segment, .. } => {
                if let Some(new_arc) = prev_idx {
                    self.try_push_auto_constraint(ConstraintKind::Concentric {
                        a: new_arc,
                        b: ArcTarget::SketchArc(arc_segment),
                    });
                }
            }
            InferredSnapTarget::Midpoint(pt) | InferredSnapTarget::Coincident(pt) => {
                if new_idx < self.points.len() && !self.projected_vertices.contains(&new_idx) {
                    self.try_push_auto_constraint(ConstraintKind::Fixed {
                        vertex: new_idx,
                        x: clean_sketch_zero(pt.x),
                        y: clean_sketch_zero(pt.y),
                    });
                }
            }
        }
    }

    /// Commit deterministic implicit orthogonality (`H`/`V`) and corner anchor constraints
    /// for pointer-drawn rectangles (`rect` / `center_rect`).
    pub(crate) fn apply_rectangle_inferred_constraints(
        &mut self,
        anchor: Point2,
        anchor_target: Option<InferredSnapTarget>,
        second: Point2,
        second_target: Option<InferredSnapTarget>,
        is_center_rect: bool,
    ) {
        if !self.auto_constrain || self.points.len() != 4 {
            return;
        }
        let find_corner = |pt: Point2| {
            self.points
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| a.distance(pt).total_cmp(&b.distance(pt)))
                .filter(|(_, p)| p.distance(pt) <= 1e-4)
                .map(|(i, _)| i)
        };
        let fix_if_snapped = |inf: &mut Self, pt: Point2, target: Option<InferredSnapTarget>| {
            let fixed_pt = match target {
                Some(InferredSnapTarget::Origin) => Some(Point2::new(0.0, 0.0)),
                Some(InferredSnapTarget::Midpoint(p) | InferredSnapTarget::Coincident(p)) => {
                    Some(p)
                }
                _ => None,
            };
            if let Some(p) = fixed_pt
                && let Some(vertex) = find_corner(pt)
                && !inf.projected_vertices.contains(&vertex)
            {
                inf.try_push_auto_constraint(ConstraintKind::Fixed {
                    vertex,
                    x: clean_sketch_zero(p.x),
                    y: clean_sketch_zero(p.y),
                });
            }
        };

        if !is_center_rect {
            fix_if_snapped(self, anchor, anchor_target);
        }
        for kind in [
            ConstraintKind::Horizontal { segment: 0 },
            ConstraintKind::Vertical { segment: 1 },
            ConstraintKind::Horizontal { segment: 2 },
            ConstraintKind::Vertical { segment: 3 },
        ] {
            self.try_push_auto_constraint(kind);
        }
        if !is_center_rect {
            fix_if_snapped(self, second, second_target);
        }
    }

    /// Commit deterministic implicit concentricity for pointer-drawn circles (`circle`).
    pub(crate) fn apply_circle_inferred_constraints(
        &mut self,
        anchor_target: Option<InferredSnapTarget>,
    ) {
        if !self.auto_constrain || self.arcs.is_empty() {
            return;
        }
        match anchor_target {
            Some(InferredSnapTarget::ConcentricProjected { index, center }) => {
                self.try_push_auto_constraint(ConstraintKind::Concentric {
                    a: 0,
                    b: ArcTarget::ProjectedCircle {
                        index,
                        center: Point2::new(
                            clean_sketch_zero(center.x),
                            clean_sketch_zero(center.y),
                        ),
                    },
                });
            }
            Some(InferredSnapTarget::ConcentricArc { arc_segment, .. }) => {
                self.try_push_auto_constraint(ConstraintKind::Concentric {
                    a: 0,
                    b: ArcTarget::SketchArc(arc_segment),
                });
            }
            _ => {}
        }
    }

    /// Before closure the index after the last line belongs to the next
    /// segment the user draws, which need not go back to the first point.
    pub(crate) fn infer_closing_edge(&mut self) {
        if !self.auto_constrain || self.points.len() < 3 {
            return;
        }
        let segment = self.points.len() - 1;
        let last = self.points[segment];
        let first = self.points[0];
        let dx = first.x - last.x;
        let dy = first.y - last.y;
        let len = dx.hypot(dy);
        if !len.is_finite() || len <= 0.05 {
            return;
        }

        // 1. Axis-aligned closing edge (`V` or `H`) when prior geometry is axis-aligned or >= 3 pts.
        if (last.x - first.x).abs() <= 1e-6 && (last.y - first.y).abs() > 0.05 {
            self.try_push_auto_constraint(ConstraintKind::Vertical { segment });
            return;
        }
        if (last.y - first.y).abs() <= 1e-6 && (last.x - first.x).abs() > 0.05 {
            self.try_push_auto_constraint(ConstraintKind::Horizontal { segment });
            return;
        }

        // 2. Tangent leaving an immediately preceding arc segment.
        let prev_seg = segment - 1;
        if let Some(&(_, through)) = self.arcs.iter().find(|(after, _)| *after == prev_seg)
            && let Some(tan_dir) = arc_tangent_at_end(self.points[prev_seg], through, last)
        {
            let u = Point2::new(dx / len, dy / len);
            if (u.x * tan_dir.y - u.y * tan_dir.x).abs() <= CLOSING_ANGLE_TOL_SIN {
                self.try_push_auto_constraint(ConstraintKind::Tangent {
                    line: segment,
                    arc: prev_seg,
                });
                return;
            }
        }

        // 3. Perpendicular or Parallel closing edge for rotated polygons.
        let u_close = Point2::new(dx / len, dy / len);
        for ref_seg in (0..segment).rev() {
            if self.arcs.iter().any(|(after, _)| *after == ref_seg) {
                continue;
            }
            let a = self.points[ref_seg];
            let b = self.points[ref_seg + 1];
            let slen = a.distance(b);
            if slen <= 1e-6 {
                continue;
            }
            let u = Point2::new((b.x - a.x) / slen, (b.y - a.y) / slen);
            if u.x.abs() < 1e-4 || u.y.abs() < 1e-4 {
                continue;
            }
            if (u_close.x * u.x + u_close.y * u.y).abs() <= CLOSING_ANGLE_TOL_SIN
                && self.try_push_auto_constraint(ConstraintKind::Perpendicular {
                    a: ref_seg,
                    b: segment,
                })
            {
                return;
            }
            if (u_close.x * u.y - u_close.y * u.x).abs() <= CLOSING_ANGLE_TOL_SIN
                && self.try_push_auto_constraint(ConstraintKind::Parallel {
                    a: ref_seg,
                    b: segment,
                })
            {
                return;
            }
        }
    }
}
