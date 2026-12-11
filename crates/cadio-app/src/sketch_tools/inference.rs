//! Accept only inferred constraints that keep the contour solvable.
use super::{
    clean_sketch_zero,
    constraints::{Contour, same_constraint_target},
    snap::InferredSnapTarget,
};
use crate::session::sketch_constraints::{
    self, ConstraintKind, ConstraintStatus, SketchConstraint,
};
use cadio_model::Point2;
pub(crate) fn status_text(status: ConstraintStatus) -> String {
    match status {
        ConstraintStatus::OverConstrained => "Over-constrained".to_owned(),
        ConstraintStatus::FullyConstrained => "Fully constrained".to_owned(),
        ConstraintStatus::UnderConstrained(dof) => format!("Under-constrained ({dof} DOF)"),
    }
}
pub(crate) struct Inference<'a> {
    pub points: &'a [Point2],
    pub arcs: &'a [(usize, Point2)],
    pub projected_circles: &'a [Point2],
    pub projected_vertices: &'a [usize],
    pub constraints: &'a mut Vec<SketchConstraint>,
    pub contour_closed: bool,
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
            _ => {}
        }

        let mut trial_constraints = self.constraints.clone();
        trial_constraints.push(SketchConstraint::new(kind));
        let mut trial_pts = self.points.to_vec();
        let mut trial_arcs = self.arcs.to_vec();
        let report = sketch_constraints::solve_constraints(
            &mut trial_pts,
            &mut trial_arcs,
            &trial_constraints,
            self.projected_vertices,
            None,
        );
        if matches!(report.status, ConstraintStatus::OverConstrained) {
            return false;
        }
        self.constraints.push(SketchConstraint::new(kind));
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

        // When placing a closing-corner candidate aligned with vertex 0, persist the closing segment's H/V.
        if new_idx >= 3
            && new_idx + 1 == self.points.len()
            && !self.contour_closed
            && matches!(
                target,
                InferredSnapTarget::Horizontal | InferredSnapTarget::Vertical
            )
        {
            let p_last = self.points[new_idx];
            let p_first = self.points[0];
            if (p_last.x - p_first.x).abs() <= 1e-6 && (p_last.y - p_first.y).abs() > 0.05 {
                self.try_push_auto_constraint(ConstraintKind::Vertical { segment: new_idx });
            } else if (p_last.y - p_first.y).abs() <= 1e-6 && (p_last.x - p_first.x).abs() > 0.05 {
                self.try_push_auto_constraint(ConstraintKind::Horizontal { segment: new_idx });
            }
        }
    }
}
