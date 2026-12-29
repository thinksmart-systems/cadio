//! One interpretation of the active sketch for the viewport and the inspector.
use super::*;
use crate::session::sketch_constraints::{
    ArcTarget, ConstraintKind as K, ConstraintStatus, segments_from_loop,
};

#[derive(Clone, Copy, PartialEq)]
pub(in crate::shell_nsh) enum SketchPhase {
    Empty,
    Drawing,
    Selection,
    Profile,
    Depth,
    Dimension,
    Conflict,
}

#[derive(Clone, PartialEq)]
pub(in crate::shell_nsh) struct SketchContext {
    pub phase: SketchPhase,
    pub title: String,
    pub facts: Vec<(String, String)>,
    pub choices: Vec<(&'static str, Value)>,
    pub applied: Vec<(usize, String, bool)>,
    pub selected: usize,
    pub can_finish: bool,
    pub can_switch_plane: bool,
    pub can_undo: bool,
    pub offset: f64,
    pub editing_body: bool,
    pub profile_depth: Option<f64>,
    pub has_input: bool,
}

impl Draft {
    pub(in crate::shell_nsh) fn accepts_input(&self) -> bool {
        !self.freeform.typed.is_empty()
            || self.freeform.editing.is_some()
            || (self.selection_count() < 2 && !self.conflict())
    }
    pub(super) fn conflict(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(|r| r.status == ConstraintStatus::Inconsistent)
    }
    pub(in crate::shell_nsh) fn undo_depth(&self) -> usize {
        self.history.len()
    }
    pub(in crate::shell_nsh) fn selection_count(&self) -> usize {
        self.selected_segments.len()
    }
    pub(in crate::shell_nsh) fn can_edit_dimension(&self) -> bool {
        self.freeform.editing.is_some()
            || (self.selected_segments.len() == 1
                && self
                    .contour()
                    .segment_endpoints(self.selected_segments[0])
                    .is_some()
                && !self.conflict())
    }
    pub(in crate::shell_nsh) fn drawing_state(&self) -> (String, bool, bool) {
        (
            self.active_tool(),
            self.freeform.construction,
            self.points.len() > 1
                || !self.freeform.lines.is_empty()
                || !self.projected_edges.is_empty(),
        )
    }
    fn relation_segments(&self, kind: K) -> Vec<usize> {
        match kind {
            K::Horizontal { segment }
            | K::Vertical { segment }
            | K::Radius { arc: segment, .. } => vec![segment],
            K::Equal { a, b }
            | K::Parallel { a, b }
            | K::Perpendicular { a, b }
            | K::Angle { a, b, .. }
            | K::Tangent { line: a, arc: b }
            | K::Concentric {
                a,
                b: ArcTarget::SketchArc(b),
            } => vec![a, b],
            K::Concentric { a, .. } => vec![a],
            K::Fixed { vertex, .. } => (0..self.contour().segment_count())
                .filter(|&i| {
                    self.contour()
                        .segment_endpoints(i)
                        .is_some_and(|(a, b)| a == vertex || b == vertex)
                })
                .collect(),
            K::Distance { a, b, .. } | K::Coincident { a, b } => {
                (0..self.contour().segment_count())
                    .filter(|&i| {
                        self.contour()
                            .segment_endpoints(i)
                            .is_some_and(|p| p == (a, b) || p == (b, a))
                    })
                    .collect()
            }
        }
    }
    fn selected_facts(&self) -> (String, Vec<(String, String)>) {
        let mut rows = vec![];
        let mut directions = vec![];
        let n = self.selection_count();
        let mut arcs = 0;
        for (i, &seg) in self.selected_segments.iter().enumerate() {
            let Some((a, b)) = self.contour().segment_endpoints(seg) else {
                continue;
            };
            let (a, b) = (self.points[a], self.points[b]);
            let suffix = if n == 1 {
                String::new()
            } else {
                format!(" {}", i + 1)
            };
            if let Some((_, through)) = self.arcs.iter().find(|(j, _)| *j == seg) {
                arcs += 1;
                if let Ok(cadio_model::Segment::Arc { radius, .. }) =
                    cadio_model::Segment::arc_through(a, *through, b)
                {
                    rows.push((format!("Radius{suffix}"), format!("{radius:.2} mm")));
                }
            } else {
                let length = a.distance(b);
                rows.push((format!("Length{suffix}"), format!("{length:.2} mm")));
                if length > 0. {
                    directions.push((b.y - a.y).atan2(b.x - a.x).to_degrees());
                }
            }
        }
        if let [a, b] = directions.as_slice() {
            let angle = (a - b).rem_euclid(180.).abs();
            rows.push(("Angle".into(), format!("{:.2}°", angle.min(180. - angle))));
        } else if let [angle] = directions.as_slice()
            && n == 1
        {
            rows.push((
                "Angle".into(),
                format!("{:.2}°", if angle.abs() < 0.005 { 0. } else { *angle }),
            ));
        }
        let title = match (n, arcs) {
            (1, 0) => "Line".into(),
            (1, _) => "Arc".into(),
            (_, 0) => format!("{n} lines"),
            (2, 1) => "Line + arc".into(),
            _ if arcs == n => format!("{n} arcs"),
            _ => format!("{n} segments"),
        };
        (title, rows)
    }
    pub(in crate::shell_nsh) fn context(&self) -> SketchContext {
        use SketchPhase::*;
        let selected = self.selection_count();
        let conflict = self.conflict();
        let empty = self.points.is_empty()
            && self.anchor.is_none()
            && !self.freeform.construction
            && self.freeform.projection.is_none()
            && self.freeform.lines.is_empty()
            && self.links.is_empty();
        let profile = self.freeform.closed
            && self.anchor.is_none()
            && !self.freeform.construction
            && matches!(self.tool.as_str(), "line" | "rect" | "circle")
            && !self.freeform.armed;
        let phase = if conflict {
            Conflict
        } else if self.freeform.editing.is_some() {
            Dimension
        } else if selected > 0 {
            Selection
        } else if self.entering_depth() {
            Depth
        } else if self.freeform.projection.is_some() {
            Drawing
        } else if profile || self.sizing_rectangle() {
            Profile
        } else if empty {
            Empty
        } else {
            Drawing
        };
        let (title, mut facts) = match phase {
            Selection => self.selected_facts(),
            Conflict => ("Constraint conflict".into(), vec![]),
            Dimension => ("Edit dimension".into(), vec![]),
            Depth => ("Extrude".into(), vec![]),
            Profile => ("Closed profile".into(), vec![]),
            Empty => (self.plane_label(), vec![]),
            Drawing => (self.title(), vec![]),
        };
        if phase == Profile
            && profile
            && let Ok(segments) = segments_from_loop(&self.points, &self.arcs)
        {
            let shape = cadio_model::Profile::from_segments(segments);
            if shape.check().is_ok() {
                facts.push(("Area".into(), format!("{:.2} mm²", shape.area())));
            }
        }
        let mut applied = Vec::new();
        for (i, c) in self.constraints.iter().enumerate() {
            if phase == Selection
                && !self
                    .relation_segments(c.kind)
                    .iter()
                    .any(|seg| self.selected_segments.contains(seg))
            {
                continue;
            }
            let label = match c.kind {
                K::Horizontal { .. } => "Horizontal".into(),
                K::Vertical { .. } => "Vertical".into(),
                K::Parallel { .. } => "Parallel".into(),
                K::Equal { .. } => "Equal".into(),
                K::Perpendicular { .. } => "Perpendicular".into(),
                K::Concentric { .. } => "Concentric".into(),
                K::Tangent { .. } => "Tangent".into(),
                K::Fixed { vertex, .. } => format!("Fixed point {}", vertex + 1),
                K::Distance { value, .. } => format!("Distance {value:.2} mm"),
                K::Radius { value, .. } => format!("Radius {value:.2} mm"),
                K::Coincident { .. } => "Coincident".into(),
                K::Angle { value, .. } => format!("Angle {value:.1}°"),
            };
            let label = self
                .freeform
                .bindings
                .get(&i)
                .map_or_else(|| label.clone(), |expr| format!("{label} = {expr}"));
            let implicated = conflict
                && self
                    .status
                    .as_ref()
                    .is_some_and(|r| r.conflict_sources.contains(&i));
            applied.push((i, label, implicated));
        }
        if conflict {
            applied.sort_by_key(|(_, _, flag)| !*flag);
        }
        SketchContext {
            phase,
            title,
            facts,
            selected,
            applied,
            choices: if phase == Selection {
                self.constraint_actions()
            } else {
                vec![]
            },
            can_finish: !conflict
                && self.freeform.editing.is_none()
                && self.anchor.is_none()
                && !self.freeform.armed
                && !self.freeform.construction
                && (self.sizing_rectangle()
                    || self.points.len() >= 3
                    || (self.points.len() == 2 && !self.arcs.is_empty())),
            can_switch_plane: phase == Empty && self.face.is_none() && self.edit_id.is_none(),
            can_undo: !self.history.is_empty(),
            offset: self.offset_input(),
            editing_body: self.edit_id.is_some(),
            // Rectangles and circles finish on the second point.
            profile_depth: (profile
                || phase == Depth
                || (self.anchor.is_some()
                    && !self.freeform.construction
                    && matches!(self.tool.as_str(), "rect" | "circle")))
            .then(|| self.depth()),
            has_input: !self.freeform.typed.trim().is_empty(),
        }
    }
    pub(super) fn inspect_relation(
        &mut self,
        name: &str,
    ) -> Option<Result<CallOutcome, CommandError>> {
        let (op, index) = if let Some(index) = name.strip_prefix("sketch:constraint:") {
            ("locate", index)
        } else {
            name.strip_prefix("sketch:relation:")?.split_once(':')?
        };
        let index = index.parse::<usize>().ok()?;
        let kind = self.constraints.get(index)?.kind;
        match op {
            "locate" => {
                self.selected_segments = self.relation_segments(kind);
                self.freeform.editing = None;
                self.freeform.projection = None;
                self.freeform.typed.clear();
                if matches!(kind, K::Radius { .. } | K::Distance { .. }) && !self.conflict() {
                    self.freeform.editing = Some(index);
                    self.freeform.typed = self.input_context().1;
                }
            }
            "remove" => {
                self.remember(self.step());
                self.constraints.remove(index);
                self.freeform.editing = None;
                self.freeform.typed.clear();
                self.freeform.bindings = std::mem::take(&mut self.freeform.bindings)
                    .into_iter()
                    .filter(|(i, _)| *i != index)
                    .map(|(i, expr)| (if i > index { i - 1 } else { i }, expr))
                    .collect();
                self.solve(None);
            }
            _ => return None,
        }
        Some(Ok(done(
            json!({"index":index,"action":op,"editing":self.freeform.editing,"selected_segments":self.selected_segments}),
        )))
    }
}

impl Workbench {
    pub(in crate::shell_nsh) fn clear_sketch_selection(&mut self) -> bool {
        let Some(d) = self.tabs[self.active].sketch.as_mut() else {
            return false;
        };
        let had = d.freeform.projection.take().is_some() || !d.selected_segments.is_empty();
        d.selected_segments.clear();
        had
    }
}
