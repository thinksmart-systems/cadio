use super::clean_sketch_zero;
use crate::session::sketch_constraints::{self, ArcTarget, ConstraintKind};
use cadio_model::Point2;
use serde_json::Value;
pub(crate) struct Contour<'a> {
    pub points: &'a [Point2],
    pub arcs: &'a [(usize, Point2)],
    pub projected_circles: &'a [Point2],
    pub selected_segments: &'a [usize],
}
impl Contour<'_> {
    pub(crate) fn segment_count(&self) -> usize {
        if self.points.len() < 2 {
            0
        } else if self.points.len() == 2 && self.arcs.is_empty() {
            1
        } else {
            self.points.len()
        }
    }

    pub(crate) fn segment_endpoints(&self, segment: usize) -> Option<(usize, usize)> {
        let count = self.segment_count();
        if segment >= count {
            return None;
        }
        Some((segment, (segment + 1) % self.points.len()))
    }
}
fn resolve_segment_pair(
    sketch: &Contour,
    param_seg: Option<usize>,
    param_other: Option<usize>,
    label: &str,
) -> Result<(usize, usize), String> {
    match (param_seg, param_other) {
        (Some(a), Some(b)) => Ok((a, b)),
        (Some(a), None) => {
            let b = sketch
                .selected_segments
                .iter()
                .rev()
                .copied()
                .find(|&seg| seg != a)
                .ok_or_else(|| format!("select two segments first for `{label}`"))?;
            Ok((a, b))
        }
        (None, Some(b)) => {
            let a = sketch
                .selected_segments
                .iter()
                .rev()
                .copied()
                .find(|&seg| seg != b)
                .ok_or_else(|| format!("select two segments first for `{label}`"))?;
            Ok((a, b))
        }
        (None, None) => {
            let n = sketch.selected_segments.len();
            if n < 2 {
                return Err(format!("select two segments first for `{label}`"));
            }
            Ok((
                sketch.selected_segments[n - 2],
                sketch.selected_segments[n - 1],
            ))
        }
    }
}

pub(crate) fn same_constraint_target(existing: ConstraintKind, incoming: ConstraintKind) -> bool {
    match (existing, incoming) {
        (ConstraintKind::Horizontal { segment: a }, ConstraintKind::Horizontal { segment: b })
        | (ConstraintKind::Vertical { segment: a }, ConstraintKind::Vertical { segment: b }) => {
            a == b
        }
        (ConstraintKind::Equal { a: a0, b: b0 }, ConstraintKind::Equal { a: a1, b: b1 }) => {
            (a0 == a1 && b0 == b1) || (a0 == b1 && b0 == a1)
        }
        (
            ConstraintKind::Concentric { a: a0, b: t0 },
            ConstraintKind::Concentric { a: a1, b: t1 },
        ) => match (t0, t1) {
            (ArcTarget::SketchArc(b0), ArcTarget::SketchArc(b1)) => {
                (a0 == a1 && b0 == b1) || (a0 == b1 && b0 == a1)
            }
            (
                ArcTarget::ProjectedCircle { index: i0, .. },
                ArcTarget::ProjectedCircle { index: i1, .. },
            ) => a0 == a1 && i0 == i1,
            _ => false,
        },
        (
            ConstraintKind::Distance { a: a0, b: b0, .. },
            ConstraintKind::Distance { a: a1, b: b1, .. },
        ) => (a0 == a1 && b0 == b1) || (a0 == b1 && b0 == a1),
        (ConstraintKind::Parallel { a: a0, b: b0 }, ConstraintKind::Parallel { a: a1, b: b1 })
        | (
            ConstraintKind::Perpendicular { a: a0, b: b0 },
            ConstraintKind::Perpendicular { a: a1, b: b1 },
        ) => (a0 == a1 && b0 == b1) || (a0 == b1 && b0 == a1),
        (ConstraintKind::Fixed { vertex: v0, .. }, ConstraintKind::Fixed { vertex: v1, .. }) => {
            v0 == v1
        }
        (
            ConstraintKind::Tangent { line: l0, arc: a0 },
            ConstraintKind::Tangent { line: l1, arc: a1 },
        ) => l0 == l1 && a0 == a1,
        (ConstraintKind::Radius { arc: a0, .. }, ConstraintKind::Radius { arc: a1, .. }) => {
            a0 == a1
        }
        (
            ConstraintKind::Coincident { a: a0, b: b0 },
            ConstraintKind::Coincident { a: a1, b: b1 },
        )
        | (
            ConstraintKind::Angle { a: a0, b: b0, .. },
            ConstraintKind::Angle { a: a1, b: b1, .. },
        ) => (a0 == a1 && b0 == b1) || (a0 == b1 && b0 == a1),
        _ => false,
    }
}
pub(crate) fn parse(sketch: &Contour, params: &Value) -> Result<ConstraintKind, String> {
    let kind_word = params
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing constraint `kind`".to_owned())?;
    let param_seg = params
        .get("segment")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    let param_other = params
        .get("other_segment")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    let param_proj = params
        .get("projected_index")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    let param_points = params
        .get("points")
        .and_then(Value::as_array)
        .and_then(|arr| {
            Some([
                arr.first()?.as_u64()? as usize,
                arr.get(1)?.as_u64()? as usize,
            ])
        });
    let param_val = params.get("value").and_then(Value::as_f64);
    let param_vertex = params
        .get("vertex")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    let param_x = params.get("x").and_then(Value::as_f64);
    let param_y = params.get("y").and_then(Value::as_f64);
    let param_line = params
        .get("line")
        .and_then(Value::as_u64)
        .map(|n| n as usize);
    let param_arc = params
        .get("arc")
        .and_then(Value::as_u64)
        .map(|n| n as usize);

    let kind = match kind_word {
        "horizontal" => {
            let seg = param_seg
                .or_else(|| sketch.selected_segments.last().copied())
                .ok_or_else(|| "select a segment first for `horizontal`".to_owned())?;
            ConstraintKind::Horizontal { segment: seg }
        }
        "vertical" => {
            let seg = param_seg
                .or_else(|| sketch.selected_segments.last().copied())
                .ok_or_else(|| "select a segment first for `vertical`".to_owned())?;
            ConstraintKind::Vertical { segment: seg }
        }
        "equal" => {
            let (a, b) = resolve_segment_pair(sketch, param_seg, param_other, "equal")?;
            ConstraintKind::Equal { a, b }
        }
        "parallel" => {
            let (a, b) = resolve_segment_pair(sketch, param_seg, param_other, "parallel")?;
            ConstraintKind::Parallel { a, b }
        }
        "perpendicular" => {
            let (a, b) = resolve_segment_pair(sketch, param_seg, param_other, "perpendicular")?;
            ConstraintKind::Perpendicular { a, b }
        }
        "concentric" => {
            let a = param_seg
                .or_else(|| {
                    sketch
                        .selected_segments
                        .iter()
                        .copied()
                        .find(|seg| sketch.arcs.iter().any(|(after, _)| after == seg))
                })
                .ok_or_else(|| "select an arc segment first for `concentric`".to_owned())?;
            let target = if let Some(b) = param_other {
                ArcTarget::SketchArc(b)
            } else if let Some(idx) = param_proj {
                let center = sketch.projected_circles.get(idx).copied().ok_or_else(|| {
                    format!(
                        "projected circle index {idx} is out of bounds ({} projected circles)",
                        sketch.projected_circles.len()
                    )
                })?;
                ArcTarget::ProjectedCircle { index: idx, center }
            } else {
                let other_arc =
                    sketch.selected_segments.iter().rev().copied().find(|&seg| {
                        seg != a && sketch.arcs.iter().any(|(after, _)| *after == seg)
                    });
                if let Some(b) = other_arc {
                    ArcTarget::SketchArc(b)
                } else if let Some(&center) = sketch.projected_circles.first() {
                    ArcTarget::ProjectedCircle { index: 0, center }
                } else {
                    return Err(
                        "select a second arc or project a circular edge for `concentric`"
                            .to_owned(),
                    );
                }
            };
            ConstraintKind::Concentric { a, b: target }
        }
        "distance" => {
            let value = param_val
                .ok_or_else(|| "`distance` constraint requires a positive `value`".to_owned())?;
            let (a, b) = if let Some([p0, p1]) = param_points {
                (p0, p1)
            } else {
                let seg = param_seg
                    .or_else(|| sketch.selected_segments.last().copied())
                    .ok_or_else(|| {
                        "select a segment or specify `points` for `distance`".to_owned()
                    })?;
                sketch.segment_endpoints(seg).ok_or_else(|| {
                    format!(
                        "segment index {seg} is out of bounds for {} segments",
                        sketch.segment_count()
                    )
                })?
            };
            ConstraintKind::Distance { a, b, value }
        }
        "fixed" => {
            if param_x.is_some() != param_y.is_some() {
                return Err(
                    "`fixed` constraint requires both `x` and `y` when specifying coordinates"
                        .to_owned(),
                );
            }
            let vertex = param_vertex
                .or_else(|| {
                    sketch
                        .selected_segments
                        .last()
                        .and_then(|&seg| sketch.segment_endpoints(seg).map(|(a, _)| a))
                })
                .unwrap_or(0);
            let pt = sketch.points.get(vertex).copied().ok_or_else(|| {
                format!(
                    "vertex index {vertex} is out of bounds for {} points",
                    sketch.points.len()
                )
            })?;
            let (x, y) = match (param_x, param_y) {
                (Some(x), Some(y)) => (clean_sketch_zero(x), clean_sketch_zero(y)),
                _ => (clean_sketch_zero(pt.x), clean_sketch_zero(pt.y)),
            };
            ConstraintKind::Fixed { vertex, x, y }
        }
        "tangent" => {
            let is_arc = |seg: usize| sketch.arcs.iter().any(|(after, _)| *after == seg);
            let (line, arc) = if param_line.is_some() || param_arc.is_some() {
                let line = param_line
                    .or_else(|| {
                        sketch
                            .selected_segments
                            .iter()
                            .rev()
                            .copied()
                            .find(|&s| !is_arc(s) && Some(s) != param_arc)
                    })
                    .ok_or_else(|| {
                        "select a straight segment or specify `line` for `tangent`".to_owned()
                    })?;
                let arc = param_arc
                    .or_else(|| {
                        sketch
                            .selected_segments
                            .iter()
                            .rev()
                            .copied()
                            .find(|&s| is_arc(s) && s != line)
                    })
                    .ok_or_else(|| {
                        "select an arc segment or specify `arc` for `tangent`".to_owned()
                    })?;
                (line, arc)
            } else if param_seg.is_some() || param_other.is_some() {
                let (a, b) = resolve_segment_pair(sketch, param_seg, param_other, "tangent")?;
                if is_arc(a) && !is_arc(b) {
                    (b, a)
                } else {
                    (a, b)
                }
            } else {
                if sketch.selected_segments.len() < 2 {
                    return Err(
                        "select one straight segment and one arc segment for `tangent`".to_owned(),
                    );
                }
                let straight = sketch
                    .selected_segments
                    .iter()
                    .rev()
                    .copied()
                    .find(|&s| !is_arc(s));
                let arc = sketch
                    .selected_segments
                    .iter()
                    .rev()
                    .copied()
                    .find(|&s| is_arc(s));
                match (straight, arc) {
                    (Some(l), Some(a)) => (l, a),
                    _ => {
                        let n = sketch.selected_segments.len();
                        (
                            sketch.selected_segments[n - 2],
                            sketch.selected_segments[n - 1],
                        )
                    }
                }
            };
            ConstraintKind::Tangent { line, arc }
        }
        "radius" => {
            let value = param_val
                .ok_or_else(|| "`radius` constraint requires a positive `value`".to_owned())?;
            let arc = param_arc
                .or(param_seg)
                .or_else(|| {
                    sketch
                        .selected_segments
                        .iter()
                        .rev()
                        .copied()
                        .find(|seg| sketch.arcs.iter().any(|(after, _)| after == seg))
                })
                .ok_or_else(|| "select an arc segment first for `radius`".to_owned())?;
            ConstraintKind::Radius { arc, value }
        }
        "coincident" => {
            let [a, b] = param_points
                .ok_or_else(|| "`coincident` constraint requires `points: [a, b]`".to_owned())?;
            ConstraintKind::Coincident { a, b }
        }
        "angle" => {
            let value = param_val.ok_or_else(|| {
                "`angle` constraint requires a `value` in [0, 180] degrees".to_owned()
            })?;
            let (a, b) = resolve_segment_pair(sketch, param_seg, param_other, "angle")?;
            ConstraintKind::Angle { a, b, value }
        }
        other => return Err(format!("unknown constraint kind `{other}`")),
    };

    sketch_constraints::validate_constraint(
        kind,
        sketch.points,
        sketch.arcs,
        sketch.projected_circles,
    )?;

    Ok(kind)
}

pub(crate) fn constraint_kind_name(kind: ConstraintKind) -> &'static str {
    match kind {
        ConstraintKind::Horizontal { .. } => "horizontal",
        ConstraintKind::Vertical { .. } => "vertical",
        ConstraintKind::Equal { .. } => "equal",
        ConstraintKind::Concentric { .. } => "concentric",
        ConstraintKind::Distance { .. } => "distance",
        ConstraintKind::Parallel { .. } => "parallel",
        ConstraintKind::Perpendicular { .. } => "perpendicular",
        ConstraintKind::Fixed { .. } => "fixed",
        ConstraintKind::Tangent { .. } => "tangent",
        ConstraintKind::Radius { .. } => "radius",
        ConstraintKind::Coincident { .. } => "coincident",
        ConstraintKind::Angle { .. } => "angle",
    }
}
