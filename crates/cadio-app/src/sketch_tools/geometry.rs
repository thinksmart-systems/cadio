//! Closed contours, construction geometry and associative references used by both UI hosts.
use super::{clean_sketch_zero, projection::ProjectedEdgeRef, snap::clean_point};
use crate::session::sketch_constraints::{
    self, ConstraintKind, ProfileLoop, SketchConstraint, SolveReport, mirror_points_across_line,
    trim_segment_at_intersections,
};
use cadio_model::Point2;
use serde_json::{Value, json};
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ConstructionSegment {
    pub from: cadio_model::Point2,
    pub to: cadio_model::Point2,
}

#[derive(Default)]
pub(crate) struct Geometry {
    pub points: Vec<Point2>,
    pub arcs: Vec<(usize, Point2)>,
    pub contour_closed: bool,
    pub constraints: Vec<SketchConstraint>,
    pub splines: Vec<cadio_model::SketchSpline>,
    pub selected_segments: Vec<usize>,
    pub construction_lines: Vec<ConstructionSegment>,
    pub projected_edges: Vec<ProjectedEdgeRef>,
    pub projection_links: Vec<cadio_model::ProjectedEdgeLink>,
    pub extra_contours: Vec<ProfileLoop>,
    pub pending_constraint_bindings: std::collections::BTreeMap<usize, String>,
    pub solve_report: Option<SolveReport>,
}
impl Geometry {
    fn segment_count(&self) -> usize {
        self.contour().segment_count()
    }
    fn segment_endpoints(&self, segment: usize) -> Option<(usize, usize)> {
        self.contour().segment_endpoints(segment)
    }
    fn contour(&self) -> super::constraints::Contour<'_> {
        super::constraints::Contour {
            points: &self.points,
            arcs: &self.arcs,
            projected_circles: &[],
            selected_segments: &self.selected_segments,
        }
    }
    fn re_solve(&mut self, pinned: Option<usize>) {
        let anchors: Vec<_> =
            crate::session::projection::profile_anchors(&self.points, &self.projection_links)
                .into_iter()
                .flat_map(|reference| reference.vertices.into_iter().flatten())
                .collect();
        self.solve_report = Some(sketch_constraints::solve_constraints(
            &mut self.points,
            &mut self.arcs,
            &self.constraints,
            &anchors,
            pinned,
        ));
    }
    /// The straight segments of the contour, as `(segment index, from, to)`, in contour order.
    fn straight_segments(&self) -> Vec<(usize, cadio_model::Point2, cadio_model::Point2)> {
        let count = if self.contour_closed {
            self.segment_count()
        } else {
            self.points.len().saturating_sub(1)
        };
        (0..count)
            .filter(|idx| !self.arcs.iter().any(|(after, _)| after == idx))
            .filter_map(|idx| {
                let (a, b) = self.segment_endpoints(idx)?;
                Some((idx, self.points[a], self.points[b]))
            })
            .collect()
    }

    /// The vertex two distinct straight segments share, or the point where they cross.
    fn shared_corner(
        first: (usize, cadio_model::Point2, cadio_model::Point2),
        second: (usize, cadio_model::Point2, cadio_model::Point2),
    ) -> Result<cadio_model::Point2, String> {
        for start in [first.1, first.2] {
            if start.distance(second.1) <= 1e-6 || start.distance(second.2) <= 1e-6 {
                return Ok(start);
            }
        }
        // Overlapping ends were handled above; anything else must cross.
        let planar = |a: cadio_model::Point2, b: cadio_model::Point2| (b.x - a.x, b.y - a.y);
        let da = planar(first.1, first.2);
        let db = planar(second.1, second.2);
        let denominator = da.0 * db.1 - da.1 * db.0;
        if denominator.abs() <= 1e-9 {
            return Err(cadio_kernel::SketchEditError::Parallel.words().to_owned());
        }
        let delta = planar(first.1, second.1);
        let t = (delta.0 * db.1 - delta.1 * db.0) / denominator;
        let s = (delta.0 * da.1 - delta.1 * da.0) / denominator;
        if !(0.0..=1.0).contains(&t) || !(0.0..=1.0).contains(&s) {
            return Err("the two segments are not joined at a corner".to_owned());
        }
        Ok(clean_point(cadio_model::Point2::new(
            first.1.x + da.0 * t,
            first.1.y + da.1 * t,
        )))
    }

    fn insert_corner_segment(
        &mut self,
        first: (usize, cadio_model::Point2, cadio_model::Point2),
        second: (usize, cadio_model::Point2, cadio_model::Point2),
        bevel: (cadio_model::Point2, cadio_model::Point2),
    ) -> Result<usize, String> {
        self.rewrite_corner(first, second, bevel, None)
    }

    fn insert_corner_arc(
        &mut self,
        first: (usize, cadio_model::Point2, cadio_model::Point2),
        second: (usize, cadio_model::Point2, cadio_model::Point2),
        arc: (
            cadio_model::Point2,
            cadio_model::Point2,
            cadio_model::Point2,
        ),
    ) -> Result<usize, String> {
        self.rewrite_corner(first, second, (arc.0, arc.2), Some(arc.1))
    }

    /// Replace the vertex the two segments share with `bevel.0` and `bevel.1` on either side, and
    /// put the bevel segment between them. `through` makes that new segment an arc instead.
    ///
    /// `incoming` ends at the corner and `outgoing` begins there, so the loop reads
    /// `… incoming, corner, outgoing …`; `bevel.0` sits on `incoming` and `bevel.1` on `outgoing`.
    fn rewrite_corner(
        &mut self,
        first: (usize, cadio_model::Point2, cadio_model::Point2),
        second: (usize, cadio_model::Point2, cadio_model::Point2),
        bevel: (cadio_model::Point2, cadio_model::Point2),
        through: Option<cadio_model::Point2>,
    ) -> Result<usize, String> {
        let count = self.points.len();
        if count < 3 {
            return Err("a fillet or chamfer needs a closed outline".to_owned());
        }
        // Whichever way round the caller named them, one segment ends where the other begins.
        let (incoming, (cut_in, cut_out)) = if (first.0 + 1) % count == second.0 {
            (first, bevel)
        } else if (second.0 + 1) % count == first.0 {
            (second, (bevel.1, bevel.0))
        } else {
            return Err(
                "a fillet or chamfer joins two segments that share a vertex in the outline"
                    .to_owned(),
            );
        };
        let corner_vertex = (incoming.0 + 1) % count;
        for (idx, &pt) in self.points.iter().enumerate() {
            if idx == corner_vertex {
                continue;
            }
            if pt.distance(cut_in) <= 1e-9 || pt.distance(cut_out) <= 1e-9 {
                return Err("the fillet or chamfer would collide with another vertex".to_owned());
            }
        }

        let old_points = self.points.clone();
        let old_arcs = self.arcs.clone();
        // The new loop runs from the cut on the incoming segment, to the cut on the outgoing one,
        // then round the vertices between them and back to the cut it started from.
        let mut next_points: Vec<cadio_model::Point2> = Vec::with_capacity(count + 1);
        next_points.push(cut_in);
        next_points.push(cut_out);
        next_points.extend((1..count).map(|step| old_points[(corner_vertex + step) % count]));

        let mut next_arcs: Vec<(usize, cadio_model::Point2)> =
            Vec::with_capacity(old_arcs.len() + 1);
        for (after, through_pt) in old_arcs {
            // The two segments either side of the corner are cut back to their tangent points, so
            // neither survives whole; a fillet or a bevel rounds straight segments.
            if after == corner_vertex || (after + 1) % count == corner_vertex {
                return Err(
                    "a fillet or chamfer needs straight segments either side of the corner"
                        .to_owned(),
                );
            }
            // An old segment starting at the vertex `k` steps past the corner keeps its direction,
            // so it becomes the new segment `k + 1` (segment 0 is the bevel itself).
            let k = (after + count - corner_vertex) % count;
            next_arcs.push((k + 1, through_pt));
        }
        // The bevel or the arc is the new loop's first segment, from one cut to the other.
        if let Some(through_pt) = through {
            next_arcs.push((0, through_pt));
        }

        self.points = next_points;
        self.arcs = next_arcs;
        self.contour_closed = true;
        self.selected_segments.clear();
        // A constraint names a segment or a vertex by index, and every index here moved: the corner
        // vertex is gone and one segment became two. Re-solving against the old indices would pull
        // the new arc or bevel flat, so they are dropped rather than misread — the same call
        // `trim_sketch` and `mirror_sketch` make when they restructure a closed loop.
        self.constraints.clear();
        self.pending_constraint_bindings.clear();
        Ok(self.points.len())
    }
    fn trim_sketch(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchTrimParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid trim params: {e}"))?;
        let sketch = self;
        let seg_idx = parsed
            .segment
            .or_else(|| {
                (!parsed.construction)
                    .then(|| sketch.selected_segments.last().copied())
                    .flatten()
            })
            .ok_or_else(|| "specify `segment` or select a sketch segment to trim".to_owned())?;

        let (a, b) = if parsed.construction {
            let seg = sketch.construction_lines.get(seg_idx).ok_or_else(|| {
                format!(
                    "construction segment index {seg_idx} is out of bounds ({} construction segments)",
                    sketch.construction_lines.len()
                )
            })?;
            (seg.from, seg.to)
        } else {
            let valid_segs = if sketch.contour_closed {
                sketch.segment_count()
            } else {
                sketch.points.len().saturating_sub(1)
            };
            if seg_idx >= valid_segs {
                return Err(format!(
                    "segment index {seg_idx} is out of bounds for {valid_segs} trimmable segments"
                ));
            }
            if sketch.arcs.iter().any(|(after, _)| *after == seg_idx) {
                return Err(format!(
                    "segment {seg_idx} is a circular arc; trim supports straight segments"
                ));
            }
            let (ia, ib) = sketch
                .segment_endpoints(seg_idx)
                .ok_or_else(|| format!("segment index {seg_idx} has no endpoints"))?;
            (sketch.points[ia], sketch.points[ib])
        };

        let pick = parsed
            .pick
            .map(|[x, y]| cadio_model::Point2::new(x, y))
            .unwrap_or_else(|| a.midpoint(b));

        let mut cutters: Vec<(cadio_model::Point2, cadio_model::Point2)> = Vec::new();
        let contour_segs = if sketch.contour_closed {
            sketch.segment_count()
        } else {
            sketch.points.len().saturating_sub(1)
        };
        for idx in 0..contour_segs {
            if !parsed.construction && idx == seg_idx {
                continue;
            }
            if sketch.arcs.iter().any(|(after, _)| *after == idx) {
                continue;
            }
            if let Some((ia, ib)) = sketch.segment_endpoints(idx) {
                cutters.push((sketch.points[ia], sketch.points[ib]));
            }
        }
        for (idx, seg) in sketch.construction_lines.iter().enumerate() {
            if parsed.construction && idx == seg_idx {
                continue;
            }
            cutters.push((seg.from, seg.to));
        }
        for proj in &sketch.projected_edges {
            for w in proj.points.windows(2) {
                cutters.push((w[0], w[1]));
            }
        }

        let survivors = trim_segment_at_intersections(a, b, &cutters, pick);
        if survivors.len() == 1
            && survivors[0].0.distance(a) <= 1e-6
            && survivors[0].1.distance(b) <= 1e-6
        {
            return Err(format!(
                "segment {seg_idx} has no interior intersections to trim"
            ));
        }

        if parsed.construction {
            let mut next =
                Vec::with_capacity(sketch.construction_lines.len() - 1 + survivors.len());
            for (idx, seg) in sketch.construction_lines.iter().enumerate() {
                if idx == seg_idx {
                    for &(sa, sb) in &survivors {
                        next.push(ConstructionSegment { from: sa, to: sb });
                    }
                } else {
                    next.push(*seg);
                }
            }
            sketch.construction_lines = next;
        } else {
            let n = sketch.points.len();
            if sketch.contour_closed {
                let shift = (seg_idx + 1) % n;
                let mut rotated_pts = Vec::with_capacity(n + 2);
                for k in 0..n {
                    rotated_pts.push(sketch.points[(shift + k) % n]);
                }
                let mut rotated_arcs: Vec<(usize, cadio_model::Point2)> = sketch
                    .arcs
                    .iter()
                    .map(|&(after, through)| ((after + n - shift) % n, through))
                    .collect();
                let mut attached_tail = false;
                let mut attached_head = false;
                for &(s0, s1) in &survivors {
                    if !attached_tail && s0.distance(a) <= 1e-6 {
                        rotated_pts.push(s1);
                        attached_tail = true;
                    } else if !attached_head && s1.distance(b) <= 1e-6 {
                        rotated_pts.insert(0, s0);
                        for (after, _) in &mut rotated_arcs {
                            *after += 1;
                        }
                        attached_head = true;
                    } else {
                        sketch
                            .construction_lines
                            .push(ConstructionSegment { from: s0, to: s1 });
                    }
                }
                sketch.points = rotated_pts;
                sketch.arcs = rotated_arcs;
                sketch.contour_closed = false;
                sketch.constraints.clear();
                sketch.pending_constraint_bindings.clear();
            } else if n == 2 {
                let Some(&(s0, s1)) = survivors.first() else {
                    return Err("trim would remove the only remaining segment".to_owned());
                };
                sketch.points = vec![s0, s1];
                for &(sa, sb) in survivors.iter().skip(1) {
                    sketch
                        .construction_lines
                        .push(ConstructionSegment { from: sa, to: sb });
                }
            } else if seg_idx == 0 && survivors.len() == 1 && survivors[0].1.distance(b) <= 1e-6 {
                sketch.points[0] = survivors[0].0;
            } else if seg_idx + 1 == n - 1
                && survivors.len() == 1
                && survivors[0].0.distance(a) <= 1e-6
            {
                sketch.points[n - 1] = survivors[0].1;
            } else {
                let tail: Vec<cadio_model::Point2> = sketch.points.drain((seg_idx + 1)..).collect();
                for pair in tail.windows(2) {
                    sketch.construction_lines.push(ConstructionSegment {
                        from: pair[0],
                        to: pair[1],
                    });
                }
                if let Some(&(sa, sb)) = survivors.first() {
                    if sa.distance(a) <= 1e-6 {
                        sketch.points.push(sb);
                    } else {
                        sketch
                            .construction_lines
                            .push(ConstructionSegment { from: sa, to: sb });
                    }
                }
                for &(sa, sb) in survivors.iter().skip(1) {
                    sketch
                        .construction_lines
                        .push(ConstructionSegment { from: sa, to: sb });
                }
                let max_after = sketch.points.len().saturating_sub(1);
                sketch.arcs.retain(|(after, _)| *after < max_after);
                sketch.constraints.clear();
                sketch.pending_constraint_bindings.clear();
            }
            sketch.selected_segments.clear();
            sketch.re_solve(None);
        }

        Ok(json!({
            "segment": seg_idx,
            "construction": parsed.construction,
            "surviving": survivors.len(),
            "points": sketch.points.len(),
        }))
    }
    fn extend_sketch(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchExtendParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid extend params: {e}"))?;
        let sketch = self;
        let seg_idx = parsed
            .segment
            .or_else(|| {
                (!parsed.construction)
                    .then(|| sketch.selected_segments.last().copied())
                    .flatten()
            })
            .ok_or_else(|| "specify `segment` or select a sketch segment to extend".to_owned())?;

        let (a, b) = if parsed.construction {
            let seg = sketch.construction_lines.get(seg_idx).ok_or_else(|| {
                format!(
                    "construction segment index {seg_idx} is out of bounds ({} construction segments)",
                    sketch.construction_lines.len()
                )
            })?;
            (seg.from, seg.to)
        } else {
            let straight = sketch.straight_segments();
            let Some((_, a, b)) = straight.iter().find(|(idx, _, _)| *idx == seg_idx) else {
                return Err(format!(
                    "segment {seg_idx} is out of bounds or is an arc; extend supports straight segments"
                ));
            };
            (*a, *b)
        };

        let straight = sketch.straight_segments();
        // A contour segment being extended is not its own cutter; a construction segment being
        // extended is, because the loop is then ruled by the whole contour.
        let mut others: Vec<(cadio_model::Point2, cadio_model::Point2)> = straight
            .iter()
            .filter(|(idx, _, _)| parsed.construction || *idx != seg_idx)
            .map(|(_, from, to)| (*from, *to))
            .collect();
        for (idx, seg) in sketch.construction_lines.iter().enumerate() {
            if parsed.construction && idx == seg_idx {
                continue;
            }
            others.push((seg.from, seg.to));
        }
        for proj in &sketch.projected_edges {
            for w in proj.points.windows(2) {
                others.push((w[0], w[1]));
            }
        }

        // Both ends are candidates; an explicit `end` names one, otherwise the nearer meeting wins.
        let mut best: Option<(f64, bool, cadio_model::Point2)> = None;
        for extend_end in [true, false] {
            if parsed.end.is_some_and(|wanted| wanted != extend_end) {
                continue;
            }
            let Ok((moved, meeting)) =
                cadio_kernel::extend_to_first_intersection(a, b, extend_end, &others)
            else {
                continue;
            };
            let distance = if extend_end {
                b.distance(moved)
            } else {
                a.distance(moved)
            };
            if best.is_none_or(|(best, _, _)| distance < best) {
                best = Some((distance, extend_end, meeting));
            }
        }
        let Some((distance, extend_end, meeting)) = best else {
            let probe_end = parsed.end.unwrap_or(true);
            let why = cadio_kernel::extend_to_first_intersection(a, b, probe_end, &others)
                .err()
                .map(|error| error.words().to_owned())
                .unwrap_or_else(|| "nothing lies ahead of either end".to_owned());
            return Err(format!("segment {seg_idx} cannot be extended: {why}"));
        };
        if distance <= 1e-6 {
            return Err(format!("segment {seg_idx} already meets its neighbour"));
        }

        if parsed.construction {
            let seg = &mut sketch.construction_lines[seg_idx];
            if extend_end {
                seg.to = meeting;
            } else {
                seg.from = meeting;
            }
        } else {
            let count = sketch.points.len();
            let vertex = if extend_end {
                (seg_idx + 1) % count
            } else {
                seg_idx
            };
            if vertex < sketch.points.len() {
                sketch.points[vertex] = meeting;
            }
            // Keep moved vertex aligned with any Fixed constraint and update incident Distance
            // constraints so re-solving does not snap the extended segment back to its old length.
            let mut next_constraints = Vec::with_capacity(sketch.constraints.len());
            let mut next_bindings = std::collections::BTreeMap::new();
            for (old_idx, mut constraint) in sketch.constraints.drain(..).enumerate() {
                match &mut constraint.kind {
                    ConstraintKind::Fixed { vertex: v, x, y } if *v == vertex => {
                        *x = clean_sketch_zero(meeting.x);
                        *y = clean_sketch_zero(meeting.y);
                    }
                    ConstraintKind::Distance { a: va, b: vb, .. }
                        if *va == vertex || *vb == vertex =>
                    {
                        continue;
                    }
                    _ => {}
                }
                let new_idx = next_constraints.len();
                next_constraints.push(constraint);
                if let Some(expr) = sketch.pending_constraint_bindings.get(&old_idx) {
                    next_bindings.insert(new_idx, expr.clone());
                }
            }
            sketch.constraints = next_constraints;
            sketch.pending_constraint_bindings = next_bindings;
            sketch.re_solve(None);
        }
        Ok(json!({
            "segment": seg_idx,
            "construction": parsed.construction,
            "from": [clean_sketch_zero(if extend_end { b.x } else { a.x }), clean_sketch_zero(if extend_end { b.y } else { a.y })],
            "to": [clean_sketch_zero(meeting.x), clean_sketch_zero(meeting.y)],
        }))
    }
    fn fillet_sketch(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchFilletParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid fillet params: {e}"))?;
        let sketch = self;
        let straight = sketch.straight_segments();
        let find = |idx: usize| {
            straight
                .iter()
                .find(|(segment, _, _)| *segment == idx)
                .copied()
                .ok_or_else(|| {
                    format!("segment {idx} is out of bounds or is an arc; a fillet joins two straight segments")
                })
        };
        let first = find(parsed.segment)?;
        let second = find(parsed.other_segment)?;
        if !sketch.contour_closed {
            return Err("an open outline has no closed corner to fillet".to_owned());
        }
        let corner = Geometry::shared_corner(first, second)?;
        let trim = cadio_kernel::fillet_corner(
            corner,
            if corner.distance(first.1) > corner.distance(first.2) {
                first.1
            } else {
                first.2
            },
            if corner.distance(second.1) > corner.distance(second.2) {
                second.1
            } else {
                second.2
            },
            parsed.radius,
        )
        .map_err(|error| error.words().to_owned())?;
        let (from, through, to) = trim
            .fillet_through()
            .ok_or_else(|| "the fillet placed no arc".to_owned())?;
        let moved = sketch.insert_corner_arc(
            (parsed.segment, trim.corner, trim.first),
            (parsed.other_segment, trim.corner, trim.second),
            (from, through, to),
        )?;
        sketch.re_solve(None);
        Ok(json!({
            "segment": parsed.segment,
            "other_segment": parsed.other_segment,
            "radius": parsed.radius,
            "tangent_length": trim.first_distance,
            "points": moved,
        }))
    }
    fn chamfer_sketch(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchChamferParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid chamfer params: {e}"))?;
        let sketch = self;
        let distance2 = parsed.distance2.unwrap_or(parsed.distance1);
        let straight = sketch.straight_segments();
        let find = |idx: usize| {
            straight
                .iter()
                .find(|(segment, _, _)| *segment == idx)
                .copied()
                .ok_or_else(|| {
                    format!("segment {idx} is out of bounds or is an arc; a chamfer joins two straight segments")
                })
        };
        let first = find(parsed.segment)?;
        let second = find(parsed.other_segment)?;
        if !sketch.contour_closed {
            return Err("an open outline has no closed corner to chamfer".to_owned());
        }
        let corner = Geometry::shared_corner(first, second)?;
        let trim = cadio_kernel::chamfer_corner(
            corner,
            if corner.distance(first.1) > corner.distance(first.2) {
                first.1
            } else {
                first.2
            },
            if corner.distance(second.1) > corner.distance(second.2) {
                second.1
            } else {
                second.2
            },
            parsed.distance1,
            distance2,
        )
        .map_err(|error| error.words().to_owned())?;
        let moved = sketch.insert_corner_segment(
            (parsed.segment, trim.corner, trim.first),
            (parsed.other_segment, trim.corner, trim.second),
            (trim.first, trim.second),
        )?;
        sketch.re_solve(None);
        Ok(json!({
            "segment": parsed.segment,
            "other_segment": parsed.other_segment,
            "distance1": parsed.distance1,
            "distance2": distance2,
            "points": moved,
        }))
    }
    fn mirror_sketch(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchMirrorParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid mirror params: {e}"))?;
        let sketch = self;
        if sketch.points.is_empty() {
            return Err("active sketch has no points to mirror".to_owned());
        }

        let axis_count = usize::from(parsed.axis_segment.is_some())
            + usize::from(parsed.axis_construction.is_some())
            + usize::from(parsed.axis_projected.is_some());
        if axis_count > 1 {
            return Err(
                "specify at most one of `axis_segment`, `axis_construction`, or `axis_projected`"
                    .to_owned(),
            );
        }

        enum MirrorAxis {
            Contour(usize, cadio_model::Point2, cadio_model::Point2),
            External(cadio_model::Point2, cadio_model::Point2),
        }

        let axis = if let Some(idx) = parsed.axis_construction {
            let seg = sketch.construction_lines.get(idx).ok_or_else(|| {
                format!(
                    "construction segment index {idx} is out of bounds ({} construction segments)",
                    sketch.construction_lines.len()
                )
            })?;
            MirrorAxis::External(seg.from, seg.to)
        } else if let Some(idx) = parsed.axis_projected {
            let proj = sketch.projected_edges.get(idx).ok_or_else(|| {
                format!(
                    "projected edge index {idx} is out of bounds ({} projected edges)",
                    sketch.projected_edges.len()
                )
            })?;
            let (Some(&a), Some(&b)) = (proj.points.first(), proj.points.last()) else {
                return Err(format!(
                    "projected edge {idx} has too few points for mirror axis"
                ));
            };
            MirrorAxis::External(a, b)
        } else if let Some(idx) = parsed.axis_segment {
            if sketch.arcs.iter().any(|(after, _)| *after == idx) {
                return Err(format!(
                    "segment {idx} is a circular arc and cannot serve as a mirror line"
                ));
            }
            let (ia, ib) = sketch.segment_endpoints(idx).ok_or_else(|| {
                format!(
                    "segment index {idx} is out of bounds for {} segments",
                    sketch.segment_count()
                )
            })?;
            MirrorAxis::Contour(idx, sketch.points[ia], sketch.points[ib])
        } else if sketch.construction_lines.len() == 1 {
            let seg = sketch.construction_lines[0];
            MirrorAxis::External(seg.from, seg.to)
        } else if let Some(&idx) = sketch.selected_segments.last() {
            if sketch.arcs.iter().any(|(after, _)| *after == idx) {
                return Err(format!(
                    "selected segment {idx} is a circular arc and cannot serve as a mirror line"
                ));
            }
            let (ia, ib) = sketch.segment_endpoints(idx).ok_or_else(|| {
                format!(
                    "selected segment index {idx} is out of bounds for {} segments",
                    sketch.segment_count()
                )
            })?;
            MirrorAxis::Contour(idx, sketch.points[ia], sketch.points[ib])
        } else {
            return Err(
                "specify `axis_segment`, `axis_construction`, or `axis_projected` (or draw 1 construction reference line)"
                    .to_owned(),
            );
        };

        let (axis_contour_idx, axis_a, axis_b) = match axis {
            MirrorAxis::Contour(idx, a, b) => (Some(idx), a, b),
            MirrorAxis::External(a, b) => (None, a, b),
        };
        if axis_a.distance(axis_b) <= 1e-6 {
            return Err("mirror reference segment has zero length".to_owned());
        }

        let target_indices: Option<Vec<usize>> = if let Some(pts) = parsed.points {
            for &idx in &pts {
                if idx >= sketch.points.len() {
                    return Err(format!(
                        "vertex index {idx} is out of bounds for {} vertices",
                        sketch.points.len()
                    ));
                }
            }
            Some(pts)
        } else if let Some(segs) = parsed.segments {
            let mut indices = Vec::new();
            for seg in segs {
                let (ia, ib) = sketch.segment_endpoints(seg).ok_or_else(|| {
                    format!(
                        "segment index {seg} is out of bounds for {} segments",
                        sketch.segment_count()
                    )
                })?;
                if !indices.contains(&ia) {
                    indices.push(ia);
                }
                if !indices.contains(&ib) {
                    indices.push(ib);
                }
            }
            Some(indices)
        } else if !sketch.selected_segments.is_empty() {
            let mut indices = Vec::new();
            for &seg in &sketch.selected_segments {
                if axis_contour_idx == Some(seg) {
                    continue;
                }
                if let Some((ia, ib)) = sketch.segment_endpoints(seg) {
                    if !indices.contains(&ia) {
                        indices.push(ia);
                    }
                    if !indices.contains(&ib) {
                        indices.push(ib);
                    }
                }
            }
            (!indices.is_empty()).then_some(indices)
        } else {
            None
        };

        let mirrored_count = if let Some(indices) = target_indices {
            let src: Vec<cadio_model::Point2> =
                indices.iter().map(|&idx| sketch.points[idx]).collect();
            let reflected = mirror_points_across_line(&src, axis_a, axis_b);
            for (&idx, pt) in indices.iter().zip(reflected.iter()) {
                sketch.points[idx] = *pt;
            }
            indices.len()
        } else {
            let mut mirrored_pts = mirror_points_across_line(&sketch.points, axis_a, axis_b);
            let arc_pts: Vec<cadio_model::Point2> = sketch.arcs.iter().map(|(_, t)| *t).collect();
            let mirrored_arc_pts = mirror_points_across_line(&arc_pts, axis_a, axis_b);
            let mut mirrored_arcs: Vec<(usize, cadio_model::Point2)> = sketch
                .arcs
                .iter()
                .zip(mirrored_arc_pts)
                .map(|(&(after, _), through)| (after, through))
                .collect();
            if sketch.contour_closed && mirrored_pts.len() >= 3 {
                let n = mirrored_pts.len();
                mirrored_pts.reverse();
                for (after, _) in &mut mirrored_arcs {
                    *after = (n + n - 2 - *after) % n;
                }
                sketch.selected_segments.clear();
                sketch.constraints.clear();
                sketch.pending_constraint_bindings.clear();
            }
            let count = mirrored_pts.len();
            sketch.points = mirrored_pts;
            sketch.arcs = mirrored_arcs;
            count
        };

        for constraint in &mut sketch.constraints {
            if let ConstraintKind::Fixed { vertex, x, y } = &mut constraint.kind
                && *vertex < sketch.points.len()
            {
                *x = clean_sketch_zero(sketch.points[*vertex].x);
                *y = clean_sketch_zero(sketch.points[*vertex].y);
            }
        }
        sketch.re_solve(None);

        Ok(json!({
            "mirrored": mirrored_count,
            "points": sketch.points.len(),
        }))
    }
    fn pattern_sketch_linear(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchPatternLinearParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid sketch.pattern_linear params: {e}"))?;
        let copies = apply_sketch_pattern(self, parsed.segments.as_deref(), |pts| {
            sketch_constraints::pattern_points_linear(
                pts,
                parsed.direction,
                parsed.count,
                parsed.spacing,
            )
        })?;
        let sketch = self;
        Ok(json!({
            "copies": copies,
            "total_contours": sketch.extra_contours.len(),
            "total_splines": sketch.splines.len(),
            "total_construction": sketch.construction_lines.len(),
        }))
    }
    fn pattern_sketch_circular(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchPatternCircularParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid sketch.pattern_circular params: {e}"))?;
        let copies = apply_sketch_pattern(self, parsed.segments.as_deref(), |pts| {
            sketch_constraints::pattern_points_circular(
                pts,
                parsed.center,
                parsed.count,
                parsed.angle_degrees,
            )
        })?;
        let sketch = self;
        Ok(json!({
            "copies": copies,
            "total_contours": sketch.extra_contours.len(),
            "total_splines": sketch.splines.len(),
            "total_construction": sketch.construction_lines.len(),
        }))
    }
    pub(crate) fn edit(&mut self, id: &str, p: &Value) -> Result<Value, String> {
        match id {
            "sketch.trim" => self.trim_sketch(p),
            "sketch.extend" => self.extend_sketch(p),
            "sketch.fillet" => self.fillet_sketch(p),
            "sketch.chamfer" => self.chamfer_sketch(p),
            "sketch.mirror" => self.mirror_sketch(p),
            "sketch.pattern_linear" => self.pattern_sketch_linear(p),
            "sketch.pattern_circular" => self.pattern_sketch_circular(p),
            _ => Err(format!("unknown sketch edit {id}")),
        }
    }
}
fn apply_sketch_pattern<F>(
    sketch: &mut Geometry,
    segments: Option<&[usize]>,
    stepper: F,
) -> Result<usize, String>
where
    F: Fn(&[cadio_model::Point2]) -> Result<Vec<Vec<cadio_model::Point2>>, String>,
{
    if let Some(seg_indices) = segments
        && !seg_indices.is_empty()
    {
        let total = sketch.segment_count();
        let mut copies = 0usize;
        let mut additions = Vec::new();
        for &seg_idx in seg_indices {
            let (ia, ib) = sketch.segment_endpoints(seg_idx).ok_or_else(|| {
                format!("segment index {seg_idx} is out of bounds ({total} segments)")
            })?;
            let stepped = stepper(&[sketch.points[ia], sketch.points[ib]])?;
            copies = stepped.len();
            for pair in stepped {
                additions.push(ConstructionSegment {
                    from: pair[0],
                    to: pair[1],
                });
            }
        }
        sketch.construction_lines.extend(additions);
        return Ok(copies);
    }

    if sketch.points.is_empty() && sketch.splines.is_empty() && sketch.construction_lines.is_empty()
    {
        return Err("active sketch has no geometry to pattern".to_owned());
    }

    let mut copies = 0usize;
    let mut new_contours = Vec::new();
    if sketch.points.len() >= 2 {
        let stepped_pts = stepper(&sketch.points)?;
        copies = stepped_pts.len();
        let stepped_arcs: Vec<Vec<cadio_model::Point2>> = if !sketch.arcs.is_empty() {
            let throughs: Vec<cadio_model::Point2> =
                sketch.arcs.iter().map(|&(_, through)| through).collect();
            stepper(&throughs)?
        } else {
            Vec::new()
        };
        for (idx, pts) in stepped_pts.into_iter().enumerate() {
            let copy_arcs = stepped_arcs
                .get(idx)
                .map(|throughs| {
                    sketch
                        .arcs
                        .iter()
                        .zip(throughs.iter())
                        .map(|(&(after, _), &through)| (after, through))
                        .collect()
                })
                .unwrap_or_default();
            new_contours.push((pts, copy_arcs));
        }
    }

    let mut new_splines = Vec::new();
    for spline in &sketch.splines {
        let stepped = stepper(&spline.control_points)?;
        copies = copies.max(stepped.len());
        for pts in stepped {
            let copy = cadio_model::SketchSpline::new(
                None,
                spline.degree,
                pts,
                spline.weights.clone(),
                spline.knots.clone(),
            )
            .map_err(|e| e.to_string())?;
            copy.validate()?;
            new_splines.push(copy);
        }
    }

    let mut new_construction = Vec::new();
    for seg in &sketch.construction_lines {
        let stepped = stepper(&[seg.from, seg.to])?;
        copies = copies.max(stepped.len());
        for pair in stepped {
            new_construction.push(ConstructionSegment {
                from: pair[0],
                to: pair[1],
            });
        }
    }

    sketch.extra_contours.extend(new_contours);
    sketch.splines.extend(new_splines);
    sketch.construction_lines.extend(new_construction);
    Ok(copies)
}
