//! Sketch constraint validation against active geometry and projected references.

use super::*;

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
        ConstraintKind::Coincident { a, b } => {
            if a >= points.len() || b >= points.len() {
                return Err(format!(
                    "vertex index out of bounds for Coincident ({a}, {b} in {} points)",
                    points.len()
                ));
            }
            if a == b {
                return Err(format!(
                    "Coincident constraint requires two distinct vertices (got {a} == {b})"
                ));
            }
            if !point_is_finite(points[a]) || !point_is_finite(points[b]) {
                return Err("Coincident constraint endpoints must be finite".to_owned());
            }
            Ok(())
        }
        ConstraintKind::Angle { a, b, value } => {
            if !value.is_finite() || !(0.0..=180.0).contains(&value) {
                return Err(format!(
                    "Angle constraint value must be finite and in [0, 180] degrees (got {value})"
                ));
            }
            if a >= count || b >= count {
                return Err(format!(
                    "segment index out of bounds for Angle ({a}, {b} in {count} segments)"
                ));
            }
            if a == b {
                return Err(format!(
                    "Angle constraint requires two distinct segments (got {a} == {b})"
                ));
            }
            if is_arc_segment(a, arcs) || is_arc_segment(b, arcs) {
                return Err("Angle constraint requires two straight segments".to_owned());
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
                return Err("Angle constraint endpoints must be finite".to_owned());
            }
            Ok(())
        }
    }
}
