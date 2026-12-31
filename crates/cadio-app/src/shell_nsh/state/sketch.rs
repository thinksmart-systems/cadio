//! Interactive plane sketch. Coordinates enter through the same command paths
//! for pointer and numeric input; the only authoring operation is CREATE_PROFILE.
use super::{CallOutcome, CommandError, Policy, Workbench, done, refusal};
use crate::sketch_tools::{SketchInputValue, circle_profile, parse_sketch_input, rectangle_points};
use cadio_model::{Plane, Point2};
use cadio_viewer::{CameraState, Vec3, Viewport};
use serde_json::{Value, json};
pub(in crate::shell_nsh) mod adaptive;
mod dimensions;
mod freeform;
mod hud;
pub(in crate::shell_nsh) mod live_inference;
use freeform::Freeform;

#[derive(Clone)]
pub(in crate::shell_nsh) struct Draft {
    plane: Plane,
    edit_id: Option<String>,
    dragging_vertex: Option<usize>,
    auto_constrain: bool,
    freeform: Freeform,
    constraints: Vec<crate::session::sketch_constraints::SketchConstraint>,
    status: Option<crate::session::sketch_constraints::SolveReport>,
    selected_segments: Vec<usize>,
    projected_edges: Vec<crate::sketch_tools::projection::ProjectedEdgeRef>,
    projected_circles: Vec<Point2>,
    projected_circle_radii: Vec<f64>,
    links: Vec<cadio_model::ProjectedEdgeLink>,
    plane_name: String,
    offset: f64,
    face: Option<String>,
    outward_sign: f64,
    tool: String,
    depth: f64,
    points: Vec<Point2>,
    arcs: Vec<(usize, Point2)>,
    anchor: Option<Point2>,
    anchor_target: Option<crate::sketch_tools::snap::InferredSnapTarget>,
    cursor: Option<Point2>,
    snap: Option<crate::sketch_tools::SketchSnapKind>,
    live_cues: Vec<crate::sketch_tools::snap::LiveConstraintCue>,
    live_guides: Vec<crate::sketch_tools::snap::SnapGuide>,
    inference_suppressed: bool,
    previous_camera: CameraState,
    preview_camera: Option<CameraState>,
    history: std::collections::VecDeque<Step>,
}

#[derive(Clone)]
struct Step {
    tool: String,
    status: Option<crate::session::sketch_constraints::SolveReport>,
    selected: Vec<usize>,
    links: Vec<cadio_model::ProjectedEdgeLink>,
    edges: Vec<crate::sketch_tools::projection::ProjectedEdgeRef>,
    circles: Vec<Point2>,
    circle_radii: Vec<f64>,
    freeform: Freeform,
    points: Vec<Point2>,
    constraints: Vec<crate::session::sketch_constraints::SketchConstraint>,
    arcs: Vec<(usize, Point2)>,
    anchor: Option<Point2>,
    anchor_target: Option<crate::sketch_tools::snap::InferredSnapTarget>,
}
impl Draft {
    fn inference(&self) -> crate::sketch_tools::inference::Inference<'_> {
        crate::sketch_tools::inference::Inference {
            points: &self.points,
            arcs: &self.arcs,
            constraints: self.constraints.clone(),
            projected_circles: &self.projected_circles,
            projected_vertices: self.projected_vertices(),
            auto_constrain: self.auto_constrain,
        }
    }

    fn projected_vertices(&self) -> Vec<usize> {
        crate::session::projection::profile_anchors(&self.points, &self.links)
            .into_iter()
            .flat_map(|reference| reference.vertices.into_iter().flatten())
            .collect()
    }

    fn offset_input(&self) -> f64 {
        self.freeform
            .typed
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && v.abs() >= 1e-6)
            .unwrap_or(1.)
    }
    pub(in crate::shell_nsh) fn active_tool(&self) -> String {
        if self.freeform.armed {
            "arc".into()
        } else if self.sizing_rectangle() || self.entering_depth() {
            "center_rect".into()
        } else {
            self.tool.clone()
        }
    }
    pub(in crate::shell_nsh) fn coincident_pair(&self) -> Option<[usize; 2]> {
        if self.selected_segments.len() != 2 || self.freeform.editing.is_some() || self.conflict() {
            return None;
        }
        let s0 = self.selected_segments[0];
        let s1 = self.selected_segments[1];
        if self.arcs.iter().any(|(n, _)| *n == s0 || *n == s1) {
            return None;
        }
        let (a0, a1) = self.contour().segment_endpoints(s0)?;
        let (b0, b1) = self.contour().segment_endpoints(s1)?;
        // Adjacent contour edges already share a topological vertex.
        if a0 == b0 || a0 == b1 || a1 == b0 || a1 == b1 {
            return None;
        }
        let candidates = [(a0, b0), (a0, b1), (a1, b0), (a1, b1)];
        let (best_a, best_b) = candidates
            .into_iter()
            .filter(|&(p, q)| p != q && p < self.points.len() && q < self.points.len())
            .min_by(|&(p0, q0), &(p1, q1)| {
                let d0 = self.points[p0].distance(self.points[q0]);
                let d1 = self.points[p1].distance(self.points[q1]);
                d0.total_cmp(&d1).then_with(|| (p0, q0).cmp(&(p1, q1)))
            })?;
        let params = json!({"kind": "coincident", "points": [best_a, best_b]});
        let candidate = crate::sketch_tools::constraints::parse(&self.contour(), &params).ok()?;
        let already = self
            .constraints
            .iter()
            .any(|c| crate::sketch_tools::constraints::same_constraint_target(c.kind, candidate));
        (!already).then_some([best_a, best_b])
    }
    pub(in crate::shell_nsh) fn can_switch_plane_unhosted(&self) -> bool {
        self.face.is_none()
            && self.edit_id.is_none()
            && self.points.is_empty()
            && self.anchor.is_none()
    }
    pub(in crate::shell_nsh) fn plane_label(&self) -> String {
        self.plane_name.to_uppercase()
    }
    pub(in crate::shell_nsh) fn title(&self) -> String {
        if let Some(i) = self.freeform.projection
            && let Some(link) = self.links.get(i)
        {
            return format!(
                "Projection of {} / edge {} · {} sampled points",
                link.entity,
                link.edge,
                link.points.len()
            );
        }
        if let Some(i) = self.freeform.editing {
            return format!("Edit dimension {} · enter a number or =expression", i + 1);
        }
        if self.entering_depth() {
            return format!("Extrude · enter depth or use {} mm", self.depth);
        }
        if self.points.is_empty()
            && self.anchor.is_none()
            && self.tool == "line"
            && !self.freeform.armed
            && !self.freeform.construction
        {
            return "Type width × height for a centred rectangle, or pick the first point.".into();
        }
        if self.freeform.closed
            && self.tool == "line"
            && !self.freeform.construction
            && !self.freeform.armed
        {
            return match self.selection_count() {
                0 => "Select an edge to constrain it.".into(),
                1 => "Enter a dimension or pick a second edge.".into(),
                _ => "Esc clears the selection.".into(),
            };
        }
        match self.active_tool().as_str() {
            "arc" if self.points.is_empty() => "Pick the start of the arc.",
            "arc" if self.freeform.through.is_none() => "Pick a point on the arc.",
            "arc" => "Pick the end of the arc.",
            "rect" if self.anchor.is_none() => "Pick the first corner.",
            "center_rect" | "circle" if self.anchor.is_none() => "Pick the centre point.",
            "rect" | "center_rect" => "Pick a corner or type width × height.",
            "circle" => "Pick the rim or enter a radius.",
            "trim" => "Pick the segment to trim.",
            "mirror" => "Pick a straight mirror axis.",
            "slot" if self.freeform.slot_end.is_some() => "Enter the slot width.",
            "slot" if self.anchor.is_none() => "Pick the first slot centre.",
            "slot" => "Pick the second slot centre.",
            _ if self.freeform.construction => "Pick points for construction geometry.",
            _ => "Pick the next point or type coordinates.",
        }
        .into()
    }
    fn step(&self) -> Step {
        Step {
            tool: self.tool.clone(),
            status: self.status.clone(),
            selected: self.selected_segments.clone(),
            links: self.links.clone(),
            edges: self.projected_edges.clone(),
            circles: self.projected_circles.clone(),
            circle_radii: self.projected_circle_radii.clone(),
            freeform: self.freeform.clone(),
            points: self.points.clone(),
            constraints: self.constraints.clone(),
            arcs: self.arcs.clone(),
            anchor: self.anchor,
            anchor_target: self.anchor_target,
        }
    }
    fn remember(&mut self, step: Step) {
        if self.points != step.points
            || self.arcs != step.arcs
            || self.links != step.links
            || self.constraints != step.constraints
        {
            self.status = Some(self.measure_constraints());
        }
        if self.history.len() >= 64 {
            self.history.pop_front();
        }
        self.history.push_back(step);
    }
    fn undo(&mut self) -> bool {
        let Some(step) = self.history.pop_back() else {
            return false;
        };
        self.restore(step);
        true
    }
    fn restore(&mut self, step: Step) {
        self.tool = step.tool;
        self.selected_segments = step.selected;
        self.status = step.status;
        self.links = step.links;
        self.projected_edges = step.edges;
        self.projected_circles = step.circles;
        self.projected_circle_radii = step.circle_radii;
        self.freeform = step.freeform;
        self.points = step.points;
        self.constraints = step.constraints;
        self.arcs = step.arcs;
        self.anchor = step.anchor;
        self.anchor_target = step.anchor_target;
        self.cursor = None;
        self.snap = None;
        self.live_cues.clear();
        self.live_guides.clear();
        self.inference_suppressed = false;
    }
    fn contour(&self) -> crate::sketch_tools::constraints::Contour<'_> {
        crate::sketch_tools::constraints::Contour {
            points: &self.points,
            arcs: &self.arcs,
            projected_circles: &self.projected_circles,
            selected_segments: &self.selected_segments,
        }
    }
    fn edit_geometry(&mut self, id: &str, p: &Value) -> Result<Value, CommandError> {
        use crate::sketch_tools::geometry::{ConstructionSegment, Geometry};
        let mut g = Geometry {
            points: self.points.clone(),
            arcs: self.arcs.clone(),
            constraints: self.constraints.clone(),
            selected_segments: self.selected_segments.clone(),
            projected_edges: self.projected_edges.clone(),
            projection_links: self.links.clone(),
            pending_constraint_bindings: self.freeform.bindings.clone(),
            contour_closed: self.freeform.closed,
            splines: self.freeform.splines.clone(),
            extra_contours: self.freeform.copies.clone(),
            construction_lines: self
                .freeform
                .lines
                .iter()
                .map(|&(from, to)| ConstructionSegment { from, to })
                .collect(),
            ..Default::default()
        };
        let out = g.edit(id, p).map_err(refusal)?;
        self.points = g.points;
        self.arcs = g.arcs;
        self.constraints = g.constraints;
        self.selected_segments = g.selected_segments;
        if let Some(r) = g.solve_report {
            self.status = Some(r.clone());
        }
        self.freeform.bindings = g.pending_constraint_bindings;
        self.freeform.editing = None;
        self.freeform.closed = g.contour_closed;
        self.freeform.copies = g.extra_contours;
        self.freeform.splines = g.splines;
        self.freeform.lines = g
            .construction_lines
            .into_iter()
            .map(|s| (s.from, s.to))
            .collect();
        Ok(out)
    }
    // Evaluate the same unpinned system as observe.sketch without moving
    // the draft or adding an undo step. Hover and selection never solve.
    fn measure_constraints(&self) -> crate::session::sketch_constraints::SolveReport {
        crate::session::sketch_constraints::solve_constraints(
            &mut self.points.clone(),
            &mut self.arcs.clone(),
            &self.constraints,
            &self.projected_vertices(),
            None,
        )
    }
    fn solve(&mut self, pinned: Option<usize>) -> crate::session::sketch_constraints::SolveReport {
        let anchors = self.projected_vertices();
        let r = crate::session::sketch_constraints::solve_constraints(
            &mut self.points,
            &mut self.arcs,
            &self.constraints,
            &anchors,
            pinned,
        );
        self.status = Some(r.clone());
        r
    }
    fn info(&self) -> Value {
        json!({"open":true,"plane":self.plane_name,"at":self.offset,"tool":self.tool,"depth":self.depth,"points":self.points.len(),"face":self.face})
    }
    fn select_tool(&mut self, tool: &str) {
        self.freeform.entering_depth = false;
        self.selected_segments.clear();
        self.freeform.projection = None;
        tool.clone_into(&mut self.tool);
        self.anchor = None;
        self.anchor_target = None;
        self.cursor = None;
        self.snap = None;
        self.live_cues.clear();
        self.live_guides.clear();
        self.inference_suppressed = false;
        self.freeform.slot_end = None;
        self.freeform.last = None;
        self.freeform.armed = false;
        self.freeform.through = None;
        if self.freeform.editing.take().is_some() {
            self.freeform.typed.clear();
        }
    }

    fn add(&mut self, p: Point2) -> Result<(), CommandError> {
        if self.tool == "slot" {
            self.slot_point(p)?;
        } else if matches!(self.tool.as_str(), "trim" | "mirror") {
            self.edit_nearest(p)?;
        } else if self.freeform.construction && self.tool == "line" {
            if let Some(prev) = self.freeform.last.replace(p)
                && prev.distance(p) > 1e-6
            {
                self.freeform.lines.push((prev, p));
            }
        } else if self.tool == "line" {
            if self.freeform.armed
                && let Some(from) = self.points.last().copied()
            {
                if let Some(through) = self.freeform.through {
                    cadio_model::Segment::arc_through(from, through, p).map_err(|_| {
                        refusal("an arc needs three distinct, non-collinear points")
                    })?;
                    self.arcs.push((self.points.len() - 1, through));
                    self.freeform.through = None;
                    self.freeform.armed = false;
                    self.points.push(p);
                } else {
                    self.freeform.through = Some(p);
                }
            } else {
                self.points.push(p);
            }
        } else if let Some(start) = self.anchor {
            let shape = match self.tool.as_str() {
                "rect" => (rectangle_points(start, p).map_err(refusal)?, vec![]),
                "center_rect" => (
                    rectangle_points(Point2::new(2. * start.x - p.x, 2. * start.y - p.y), p)
                        .map_err(refusal)?,
                    vec![],
                ),
                "circle" => circle_profile(start, start.distance(p)).map_err(refusal)?,
                _ => return Err(refusal("unsupported sketch tool")),
            };
            self.install_loop(shape);
            self.anchor = None;
        } else {
            self.anchor = Some(p);
        }
        self.cursor = Some(p);
        Ok(())
    }
    fn install_loop(&mut self, shape: crate::session::sketch_constraints::ProfileLoop) {
        let (pts, arcs) = shape;
        if self.freeform.construction {
            self.freeform.lines.extend(
                freeform::sample_outline(&pts, &arcs, true)
                    .windows(2)
                    .map(|p| (p[0], p[1])),
            );
        } else {
            self.points = pts;
            self.arcs = arcs;
            self.constraints.clear();
            self.selected_segments.clear();
            self.freeform.bindings.clear();
            self.freeform.closed = true;
            self.freeform.armed = false;
            if self.tool == "center_rect" || self.tool == "slot" {
                self.tool = "line".into();
            }
        }
    }
    // A dimension pair at the start of a blank profile is distinct from an XY coordinate.
    fn initial_size(&self, raw: &str) -> Option<(f64, f64)> {
        if self.edit_id.is_some()
            || self.anchor.is_some()
            || !self.points.is_empty()
            || self.freeform.construction
            || self.freeform.editing.is_some()
            || !matches!(self.tool.as_str(), "line" | "rect" | "center_rect")
        {
            return None;
        }
        let (w, h) =
            raw.split_once(crate::session::sketch_constraints::profile::DIMENSION_SEPARATORS)?;
        let (w, h) = (w.trim().parse::<f64>().ok()?, h.trim().parse::<f64>().ok()?);
        (w.is_finite() && h.is_finite()).then_some((w, h))
    }
    // Auto-frame only while the user has left the new sketch camera untouched.
    fn frame_input(&mut self, doc: &mut crate::session::Session) {
        let v = doc.view_mut();
        if self.preview_camera.as_ref() != Some(v.camera()) {
            self.preview_camera = None;
            return;
        }
        let Some((w, h)) = self.initial_size(&self.freeform.typed) else {
            return;
        };
        let vp = v.viewport();
        if w < 0.05 || h < 0.05 || vp.width <= 0. || vp.height <= 0. {
            return;
        }
        let scale = (w.max(h) as f32 * 1.96).max(5.) * if vp.height < 500. { 1.15 } else { 1. };
        let distance = scale * vp.height
            / vp.width.min(vp.height)
            / (2. * (cadio_viewer::FIELD_OF_VIEW_Y * 0.5).tan());
        let camera = v.camera_mut();
        camera.dolly(distance / camera.distance());
        self.preview_camera = Some(*camera);
    }
    pub(in crate::shell_nsh) fn sizing_rectangle(&self) -> bool {
        self.initial_size(&self.freeform.typed)
            .is_some_and(|(w, h)| w >= 0.05 && h >= 0.05)
    }
    pub(in crate::shell_nsh) fn entering_depth(&self) -> bool {
        self.freeform.entering_depth
            && self.freeform.editing.is_none()
            && self.selected_segments.is_empty()
    }
    fn typed_corner(&self, origin: Point2, dims: SketchInputValue) -> Point2 {
        let (x, y) = match dims {
            SketchInputValue::Single(s) => (s, s),
            SketchInputValue::Pair(x, y) => (x, y),
        };
        let sign = |size: f64, delta: f64| {
            if size > 0. && delta < -1e-6 {
                -size
            } else {
                size
            }
        };
        let cursor = self.cursor.unwrap_or(origin);
        let scale = if self.tool == "center_rect" { 0.5 } else { 1. };
        Point2::new(
            origin.x + scale * sign(x, cursor.x - origin.x),
            origin.y + scale * sign(y, cursor.y - origin.y),
        )
    }
    fn numeric(&mut self, value: &str) -> Result<(), CommandError> {
        if let Some((w, h)) = self.initial_size(value) {
            if w < 0.05 || h < 0.05 {
                return Err(refusal("width and height must each be at least 0.05"));
            }
            let pts = rectangle_points(Point2::new(-w / 2., -h / 2.), Point2::new(w / 2., h / 2.))
                .map_err(refusal)?;
            self.select_tool("line");
            self.install_loop((pts, vec![]));
            self.freeform.entering_depth = true;
            return Ok(());
        }
        if self.tool == "slot" {
            return self.slot_input(value);
        }
        match parse_sketch_input(value).map_err(refusal)? {
            SketchInputValue::Pair(x, y) if self.tool == "line" => self.add(Point2::new(x, y)),
            SketchInputValue::Pair(x, y) if self.anchor.is_none() => {
                self.anchor_target = None;
                self.add(Point2::new(x, y))
            }
            dims if matches!(self.tool.as_str(), "rect" | "center_rect") => {
                let origin = self
                    .anchor
                    .ok_or_else(|| refusal("enter the first corner or center coordinates first"))?;
                let tool_before = self.tool.clone();
                let anchor_target = self.anchor_target.take();
                let corner = self.typed_corner(origin, dims);
                self.add(corner)?;
                if let Some(anchor_target) = anchor_target {
                    self.commit_inferred_for_pointer_add(
                        &tool_before,
                        false,
                        false,
                        Some(origin),
                        Some(anchor_target),
                        0,
                        corner,
                        None,
                        false,
                    );
                }
                Ok(())
            }
            SketchInputValue::Pair(x, y) if self.tool == "circle" => {
                let center = self.anchor;
                let anchor_target = self.anchor_target.take();
                let rim = Point2::new(x, y);
                self.add(rim)?;
                if let Some(anchor_target) = anchor_target {
                    self.commit_inferred_for_pointer_add(
                        "circle",
                        false,
                        false,
                        center,
                        Some(anchor_target),
                        0,
                        rim,
                        None,
                        false,
                    );
                }
                Ok(())
            }
            SketchInputValue::Single(r) if self.tool == "circle" => {
                let center = self
                    .anchor
                    .ok_or_else(|| refusal("enter the center coordinates first"))?;
                let anchor_target = self.anchor_target.take();
                self.install_loop(circle_profile(center, r).map_err(refusal)?);
                self.anchor = None;
                self.cursor = None;
                if let Some(anchor_target) = anchor_target {
                    self.commit_inferred_for_pointer_add(
                        "circle",
                        false,
                        false,
                        Some(center),
                        Some(anchor_target),
                        0,
                        center,
                        None,
                        false,
                    );
                }
                Ok(())
            }
            SketchInputValue::Single(len) if self.tool == "line" => {
                if len <= 0. {
                    return Err(refusal("length must be positive"));
                }
                let prev = self.points.last().copied().unwrap_or(Point2::new(0., 0.));
                let dir = self
                    .cursor
                    .filter(|q| q.distance(prev) > 1e-8)
                    .unwrap_or(Point2::new(prev.x + 1., prev.y));
                let factor = len / dir.distance(prev);
                self.add(Point2::new(
                    prev.x + (dir.x - prev.x) * factor,
                    prev.y + (dir.y - prev.y) * factor,
                ))
            }
            _ => Err(refusal(
                "enter a coordinate pair, rectangle dimensions or a circle radius",
            )),
        }
    }
    fn local(
        &self,
        p: cadio_viewer::Point2,
        camera: &CameraState,
        vp: Viewport,
    ) -> Result<Point2, CommandError> {
        let hit = camera
            .on_plane(
                p,
                vp,
                world(self.plane.origin),
                Vec3::new(
                    self.plane.normal.x as f32,
                    self.plane.normal.y as f32,
                    self.plane.normal.z as f32,
                ),
            )
            .ok_or_else(|| refusal("the pointer ray misses the sketch plane"))?;
        Ok(self.plane.to_2d(cadio_model::Point3::new(
            hit.x.into(),
            hit.y.into(),
            hit.z.into(),
        )))
    }
    pub(in crate::shell_nsh) fn reference_paths(
        &self,
        camera: &CameraState,
        vp: Viewport,
    ) -> Vec<Vec<[f32; 2]>> {
        let refs = self
            .projected_edges
            .iter()
            .map(|r| r.points.clone())
            .chain(
                self.freeform
                    .copies
                    .iter()
                    .map(|(pts, arcs)| freeform::sample_outline(pts, arcs, true)),
            )
            .chain(self.freeform.splines.iter().map(|s| s.sample(32)))
            .chain(self.freeform.lines.iter().map(|(a, b)| vec![*a, *b]));
        refs.map(|line| {
            line.into_iter()
                .filter_map(|p| camera.project(world(self.plane.point_at(p.x, p.y, 0.)), vp))
                .map(|p| [p.screen.x, p.screen.y])
                .collect()
        })
        .collect()
    }
    pub(in crate::shell_nsh) fn outline(
        &self,
        camera: &CameraState,
        vp: Viewport,
    ) -> Vec<[f32; 2]> {
        let closed = self.freeform.closed
            || self
                .arcs
                .iter()
                .any(|(after, _)| *after + 1 == self.points.len());
        let mut points = freeform::sample_outline(&self.points, &self.arcs, closed);
        if self.freeform.armed
            && let (Some(from), Some(q)) = (self.points.last().copied(), self.freeform.through)
        {
            if let Some(cursor) = self.cursor
                && cadio_model::Segment::arc_through(from, q, cursor).is_ok()
            {
                let sampled = freeform::sample_outline(&[from, cursor], &[(0, q)], false);
                points.extend(sampled.into_iter().skip(1));
            } else {
                points.push(q);
                if let Some(cursor) = self.cursor {
                    points.push(cursor);
                }
            }
        } else {
            if let Some(q) = self.freeform.through {
                points.push(q);
            }
            if let (Some(a), Some(b), Some(cursor)) =
                (self.anchor, self.freeform.slot_end, self.cursor)
                && self.tool == "slot"
            {
                let radius = freeform::line_distance(a, b, cursor);
                if let Ok((path, arcs)) =
                    crate::session::sketch_constraints::slot_profile(a, b, radius)
                {
                    points.extend(freeform::sample_outline(&path, &arcs, true));
                }
            }
            if let Some(anchor) = self.anchor {
                points.push(anchor);
            }
            if let Some(cursor) = self.cursor
                && ((!closed && self.tool == "line") || self.anchor.is_some())
            {
                points.push(cursor);
            }
        }
        points
            .into_iter()
            .filter_map(|p| camera.project(world(self.plane.point_at(p.x, p.y, 0.)), vp))
            .map(|p| [p.screen.x, p.screen.y])
            .collect()
    }
}
fn world(p: cadio_model::Point3) -> Vec3 {
    Vec3::new(p.x as f32, p.y as f32, p.z as f32)
}
fn tool_name(value: &str) -> Result<&str, CommandError> {
    Ok(match value {
        "line" => "line",
        "rectangle" | "rect" => "rect",
        "center_rect" => "center_rect",
        "slot" => "slot",
        "trim" => "trim",
        "mirror" => "mirror",
        "circle" => "circle",
        _ => {
            return Err(refusal(format!(
                "sketch tool {value} is not available in the native workbench yet"
            )));
        }
    })
}

impl Workbench {
    pub(in crate::shell_nsh) fn sketch_vertex_at(&self, position: [f32; 2]) -> Option<usize> {
        let draft = self.sketch_draft()?;
        if !draft.freeform.closed || draft.tool != "line" || draft.freeform.construction {
            return None;
        }
        let v = self.session().view();
        let projected = draft.projected_vertices();
        draft
            .points
            .iter()
            .enumerate()
            .filter(|(i, _)| !projected.contains(i))
            .filter_map(|(i, q)| {
                let p = v
                    .camera()
                    .project(world(draft.plane.point_at(q.x, q.y, 0.)), v.viewport())?
                    .screen;
                let distance = (p.x - position[0]).hypot(p.y - position[1]);
                (distance <= 12.).then_some((i, distance))
            })
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(i, _)| i)
    }
    pub(in crate::shell_nsh) fn move_sketch_vertex_at(
        &mut self,
        index: usize,
        position: [f32; 2],
    ) -> Result<CallOutcome, CommandError> {
        let draft = self
            .sketch_draft()
            .ok_or_else(|| refusal("no active sketch"))?;
        let v = self.session().view();
        let q = draft.local(
            cadio_viewer::Point2::new(position[0], position[1]),
            v.camera(),
            v.viewport(),
        )?;
        let result = self.call("sketch.move_vertex", json!({"index":index,"x":q.x,"y":q.y}))?;
        if let Some(d) = self.tabs[self.active].sketch.as_mut() {
            d.dragging_vertex = Some(index);
        }
        Ok(result)
    }
    pub(in crate::shell_nsh) fn end_sketch_vertex_drag(&mut self) {
        if let Some(d) = self.tabs[self.active].sketch.as_mut() {
            d.dragging_vertex = None;
        }
    }
    pub(in crate::shell_nsh) fn cancel_sketch(&mut self) {
        let tab = &mut self.tabs[self.active];
        if let Some(draft) = tab.sketch.take() {
            *tab.session.view_mut().camera_mut() = draft.previous_camera;
        }
    }
    pub(super) fn observe_active_sketch(
        &mut self,
        params: Value,
    ) -> Result<CallOutcome, CommandError> {
        let ui = self.command_snapshot();
        let tab = &mut self.tabs[self.active];
        let mut out = self
            .registry
            .call("observe.sketch", params, &mut tab.session, &ui)?;
        if let Some(d) = &mut tab.sketch {
            let r = d.measure_constraints();
            for (key,value) in [
              ("constraints",json!(d.constraints.iter().map(|c|json!({"kind":crate::sketch_tools::constraints::constraint_kind_name(c.kind),"label":c.glyph_label()})).collect::<Vec<_>>())),
              ("vertices",json!(d.points.iter().map(|p| [p.x,p.y]).collect::<Vec<_>>())),("arcs",json!(d.arcs.iter().map(|(segment,p)| json!({"segment":segment,"through":[p.x,p.y]})).collect::<Vec<_>>())),("selected_segments",json!(d.selected_segments)),("cursor",json!(d.cursor)),("snap",json!(d.snap.map(|s|format!("{s:?}").to_lowercase()))),("inferred_cues",json!(d.live_cues.iter().map(|c| json!({"kind":c.kind,"glyph":c.glyph,"label":c.label,"commits":c.commits})).collect::<Vec<_>>())),("snap_guide_count",json!(d.live_guides.len())),("inference_suppressed",json!(d.inference_suppressed)),("projected_circles",json!(d.projected_circles.iter().map(|p| [p.x,p.y]).collect::<Vec<_>>())),("editing_dimension",json!(d.freeform.editing)),("selected_projection",json!(d.freeform.projection)),("projected_edge_links",json!(d.links)),("constraint_bindings",json!(d.freeform.bindings)),("auto_constrain",json!(d.auto_constrain)),("tool",json!(d.tool)),("plane",json!(d.plane_name)),("point_count",json!(d.points.len())),("extra_contours",json!(d.freeform.copies.len())),("construction",json!(d.freeform.lines.len())),("projected",json!(d.projected_edges.len())),("edit_target",json!(d.edit_id)),
              ("constraint_status",json!(crate::sketch_tools::inference::status_text(r.status))),
              ("dof",json!(r.dof)),("rank",json!(r.rank)),("iterations",json!(r.iterations)),("conflicting_constraints",json!(r.conflicting_constraints)),("splines",json!(d.freeform.splines.len())),("projected_links",json!(d.links.len()))
            ]{out.result[key]=value;}
        }
        Ok(out)
    }
    pub(super) fn solve_active_sketch(
        &mut self,
        params: Value,
    ) -> Result<CallOutcome, CommandError> {
        let p: crate::session::builtin::SketchSolveParams = super::parsed(params)?;
        let draft = self.tabs[self.active]
            .sketch
            .as_mut()
            .ok_or_else(|| refusal("no active sketch"))?;
        let mut opts = cadio_kernel::constraint::SolveOptions::default();
        if let Some(n) = p.max_iterations {
            opts.max_iterations = n.max(1);
        }
        if let Some(tol) = p.tolerance
            && tol.is_finite()
            && tol > 0.
        {
            opts.tolerance = tol;
        }
        let anchors = draft.projected_vertices();
        let r = crate::session::sketch_constraints::solve_constraints_with_options(
            &mut draft.points,
            &mut draft.arcs,
            &draft.constraints,
            &anchors,
            None,
            &opts,
        );
        draft.status = Some(r.clone());
        Ok(done(
            json!({"status":crate::session::sketch_constraints::constraint_status_label(r.status),"dof":r.dof,"rank":r.rank,"residual":r.residual,"iterations":r.iterations,"conflicting_constraints":r.conflicting_constraints,"redundant_constraints":r.redundant_constraints}),
        ))
    }
    pub(super) fn sketch_command(
        &mut self,
        id: &str,
        params: Value,
        policy: Option<&Policy>,
    ) -> Result<CallOutcome, CommandError> {
        let ui = self.command_snapshot();
        if !matches!(
            id,
            "sketch.begin"
                | "sketch.constrain"
                | "sketch.select_segment"
                | "sketch.rounded"
                | "sketch.trim"
                | "sketch.extend"
                | "sketch.fillet"
                | "sketch.chamfer"
                | "sketch.mirror"
                | "sketch.pattern_linear"
                | "sketch.pattern_circular"
                | "sketch.arc"
                | "sketch.construction"
                | "sketch.add_spline"
                | "sketch.edit"
                | "sketch.project_reference"
                | "sketch.project_picked"
                | "sketch.project_edges"
                | "sketch.project_edge"
                | "sketch.tool"
                | "sketch.add"
                | "sketch.hover"
                | "sketch.close"
                | "sketch.input"
                | "sketch.set_depth"
                | "sketch.undo_point"
                | "sketch.toggle_snap"
                | "sketch.move_vertex"
                | "sketch.offset"
                | "sketch.plane"
        ) {
            return Err(refusal(format!(
                "{id} is not available in the native workbench yet"
            )));
        }
        let tab = &mut self.tabs[self.active];
        let out = self
            .registry
            .call(id, params.clone(), &mut tab.session, &ui)?;
        if id == "sketch.toggle_snap" {
            self.sketch_grid_snap = !self.sketch_grid_snap;
            return Ok(done(json!({"enabled":self.sketch_grid_snap})));
        }
        if matches!(id, "sketch.begin" | "sketch.edit" | "sketch.rounded") {
            let info = &out.result;
            let name = info["plane"].as_str().unwrap_or("xy");
            let offset = info["at"].as_f64().unwrap_or_default();
            let face = info["face"].as_str().map(str::to_owned);
            let host = if face.is_some() {
                tab.session.selected_planar_face_target().map_err(refusal)?
            } else {
                None
            };
            let mut plane = tab
                .session
                .resolve_plane_word(Some(name))
                .map_err(refusal)?;
            plane.origin = plane.origin + plane.normal * offset;
            let edit_id = info["id"].as_str().map(str::to_owned);
            let mut links = Vec::new();
            let mut projected_edges = Vec::new();
            if let Some(id) = edit_id.as_deref()
                && let Some(feature) = tab.session.document_feature(id)
                && let Some(recipe) = &feature.recipe
            {
                plane = feature.placement.apply_plane(plane);
                for link in tab
                    .session
                    .saved_projection_links(recipe, plane)
                    .map_err(refusal)?
                {
                    crate::sketch_tools::projection::add_link(
                        &mut projected_edges,
                        &mut links,
                        link,
                    );
                }
            }
            let tool = tool_name(info["tool"].as_str().unwrap_or("line"))?.to_owned();
            let previous_camera = tab
                .sketch
                .as_ref()
                .map(|d| d.previous_camera)
                .unwrap_or_else(|| *tab.session.view().camera());
            let (origin, normal) = host
                .as_ref()
                .map(|h| (h.origin, h.normal))
                .unwrap_or((plane.origin, plane.normal));
            if tab.sketch.is_none() {
                let is_empty = tab.session.features().is_empty();
                let c = tab.session.view_mut().camera_mut();
                c.set_projection(cadio_viewer::Projection::Orthographic);
                if is_empty {
                    c.dolly(
                        70. / (2. * (cadio_viewer::FIELD_OF_VIEW_Y * 0.5).tan()) / c.distance(),
                    );
                }
            }
            tab.session.view_mut().camera_mut().look_normal_to(
                world(origin),
                Vec3::new(normal.x as f32, normal.y as f32, normal.z as f32),
            );
            let data = edit_id
                .as_ref()
                .map(|id| tab.session.sketch_edit_data(id))
                .transpose()
                .map_err(refusal)?;
            let initial_points = data
                .as_ref()
                .map(|d| d.points.iter().map(|p| Point2::new(p[0], p[1])).collect())
                .unwrap_or_default();
            let initial_arcs = data
                .as_ref()
                .map(|d| {
                    d.arcs
                        .iter()
                        .map(|a| (a.after, Point2::new(a.through[0], a.through[1])))
                        .collect()
                })
                .unwrap_or_default();
            let constraints = edit_id
                .as_ref()
                .map(|id| tab.session.sketch_constraints(id).to_vec())
                .unwrap_or_default();
            let bindings = edit_id
                .as_deref()
                .map(|id| dimensions::existing_bindings(&tab.session, id))
                .unwrap_or_default();
            let (projected_circles, projected_circle_radii) = host
                .as_ref()
                .map(|h| live_inference::harvest_host_face_circles(&tab.session, &h.entity, plane))
                .unwrap_or_default();
            tab.sketch = Some(Draft {
                constraints,
                status: None,
                auto_constrain: self.sketch_auto_constrain,
                selected_segments: vec![],
                edit_id,
                dragging_vertex: None,
                freeform: Freeform {
                    bindings,
                    closed: id == "sketch.edit",
                    armed: id == "sketch.rounded",
                    ..Default::default()
                },
                projected_edges,
                projected_circles,
                projected_circle_radii,
                links,
                plane,
                plane_name: name.into(),
                face,
                outward_sign: host.map_or(0., |h| h.outward_sign),
                offset,
                tool,
                depth: info["depth"].as_f64().unwrap_or(10.),
                points: initial_points,
                arcs: initial_arcs,
                anchor: None,
                anchor_target: None,
                cursor: None,
                snap: None,
                live_cues: vec![],
                live_guides: vec![],
                inference_suppressed: false,
                previous_camera,
                preview_camera: tab
                    .session
                    .features()
                    .is_empty()
                    .then(|| *tab.session.view().camera()),
                history: Default::default(),
            });
            if let Some(d) = tab.sketch.as_mut() {
                d.solve(None);
            }
            tab.drawing.close();
            self.dismiss();
            return Ok(out);
        }
        let draft = tab
            .sketch
            .as_mut()
            .ok_or_else(|| refusal("no sketch is open"))?;
        match id {
            "sketch.project_reference"
            | "sketch.project_edge"
            | "sketch.project_edges"
            | "sketch.project_picked" => {
                let before = draft.step();
                let mut projection = crate::sketch_tools::projection::Projection {
                    session: &tab.session,
                    plane: draft.plane,
                    edit_id: draft.edit_id.as_deref(),
                    projected_edges: &mut draft.projected_edges,
                    projected_circles: &mut draft.projected_circles,
                };
                let entity = params["entity"].as_str();
                let result = match id {
                    "sketch.project_edge" => projection.project_link(
                        entity.unwrap_or_default(),
                        params["edge"].as_u64().unwrap_or_default() as usize,
                        &mut draft.links,
                    ),
                    "sketch.project_reference" => projection.project_reference_geometry(
                        entity,
                        params["edge"].as_u64().map(|n| n as usize),
                    ),
                    "sketch.project_picked" => {
                        projection.project_picked_geometry(&params, &mut draft.links)
                    }
                    _ => projection
                        .project_scene_edges(entity)
                        .map(|projected| json!({"entity":entity,"projected":projected})),
                }
                .map(done)
                .map_err(refusal)?;
                draft.remember(before);
                return Ok(result);
            }
            "sketch.trim"
            | "sketch.extend"
            | "sketch.fillet"
            | "sketch.chamfer"
            | "sketch.mirror"
            | "sketch.pattern_linear"
            | "sketch.pattern_circular" => {
                let before = draft.step();
                let out = draft.edit_geometry(id, &params)?;
                draft.remember(before);
                return Ok(done(out));
            }
            "sketch.arc" => {
                draft.select_tool("line");
                draft.freeform.armed = true;
            }
            "sketch.construction" => {
                let p: crate::session::builtin::SketchConstructionParams = super::parsed(params)?;
                draft.freeform.construction = p.enabled.unwrap_or(!draft.freeform.construction);
                draft.select_tool("line");
                return Ok(done(json!({"enabled":draft.freeform.construction})));
            }
            "sketch.add_spline" => {
                let p: crate::session::builtin::SketchAddSplineParams = super::parsed(params)?;
                let spline =
                    crate::session::builtin::build_validated_sketch_spline(&p).map_err(refusal)?;
                let info = json!({"index":draft.freeform.splines.len(),"degree":spline.degree,"control_points":spline.control_points.len(),"sampled_points":spline.sample(32).len()});
                draft.remember(draft.step());
                draft.freeform.splines.push(spline);
                return Ok(done(info));
            }
            "sketch.select_segment" => {
                if params["clear"].as_bool().unwrap_or(false) {
                    draft.selected_segments.clear();
                } else if let Some(index) = params["segment"].as_u64().map(|n| n as usize) {
                    if index >= draft.contour().segment_count() {
                        return Err(refusal("segment index out of range"));
                    }
                    if let Some(pos) = draft.selected_segments.iter().position(|x| *x == index) {
                        draft.selected_segments.remove(pos);
                    } else {
                        draft.selected_segments.push(index);
                    }
                }
                draft.freeform.projection = None;
                if draft.freeform.editing.take().is_some() {
                    draft.freeform.typed.clear();
                }
                return Ok(done(
                    json!({"segment":out.result["segment"],"clear":out.result["clear"],"selected_segments":draft.selected_segments,"count":draft.selected_segments.len()}),
                ));
            }
            "sketch.constrain" => {
                let kind = crate::sketch_tools::constraints::parse(&draft.contour(), &params)
                    .map_err(refusal)?;
                draft.remember(draft.step());
                if let Some((i, c)) = draft.constraints.iter_mut().enumerate().find(|(_, c)| {
                    crate::sketch_tools::constraints::same_constraint_target(c.kind, kind)
                }) {
                    c.kind = kind;
                    draft.freeform.bindings.remove(&i);
                } else {
                    draft.constraints.push(
                        crate::session::sketch_constraints::SketchConstraint::new(kind),
                    );
                }
                let report = draft.solve(None);
                return Ok(done(
                    json!({"count":draft.constraints.len(),"status":crate::sketch_tools::inference::status_text(report.status),"dof":report.dof,"residual":report.residual}),
                ));
            }
            "sketch.add" | "sketch.hover" => {
                let super::builtin::SketchAddParams { x, y, shift, alt } = super::parsed(params)?;
                let p = cadio_viewer::Point2::new(x as f32, y as f32);
                if id == "sketch.add"
                    && draft.freeform.closed
                    && draft.tool == "line"
                    && !draft.freeform.construction
                {
                    if let Some(segment) = draft.segment_at(
                        p,
                        tab.session.view().camera(),
                        tab.session.view().viewport(),
                    ) {
                        return self.sketch_command(
                            "sketch.select_segment",
                            json!({"segment":segment}),
                            policy,
                        );
                    }
                    if !draft.selected_segments.is_empty() || draft.freeform.projection.is_some() {
                        return self.sketch_command(
                            "sketch.select_segment",
                            json!({"clear":true}),
                            policy,
                        );
                    }
                    return Ok(out);
                }
                let local = match draft.local(
                    p,
                    tab.session.view().camera(),
                    tab.session.view().viewport(),
                ) {
                    Ok(pt) => pt,
                    Err(_) if id == "sketch.hover" => {
                        draft.cursor = None;
                        draft.snap = None;
                        draft.live_cues.clear();
                        draft.live_guides.clear();
                        draft.inference_suppressed = false;
                        return Ok(out);
                    }
                    Err(e) => return Err(e),
                };
                let outcome = draft.resolve_pointer_snap(
                    local,
                    (p.x, p.y),
                    tab.session.view().camera(),
                    tab.session.view().viewport(),
                    shift,
                    alt,
                    self.sketch_grid_snap,
                );
                let local = outcome.point;
                let snap = outcome.kind;
                let target = outcome.target;
                draft.snap = snap;
                draft.inference_suppressed = outcome.suppressed;
                if id == "sketch.add" {
                    draft.live_cues.clear();
                    draft.live_guides.clear();
                    if draft.tool == "line"
                        && !draft.freeform.armed
                        && !draft.freeform.construction
                        && snap == Some(crate::sketch_tools::SketchSnapKind::CloseLoop)
                    {
                        return self.sketch_command("sketch.close", json!({}), policy);
                    }
                    let step = draft.step();
                    let tool_before = draft.tool.clone();
                    let was_arc_armed = draft.freeform.armed;
                    let had_arc_through = draft.freeform.through.is_some();
                    let anchor_before = draft.anchor;
                    let anchor_target_before = draft.anchor_target;
                    let previous = draft.points.len();
                    draft.add(local)?;
                    if anchor_before.is_none() && draft.anchor.is_some() {
                        draft.anchor_target = (!outcome.suppressed).then_some(target).flatten();
                    } else if draft.anchor.is_none() {
                        draft.anchor_target = None;
                    }
                    draft.commit_inferred_for_pointer_add(
                        &tool_before,
                        was_arc_armed,
                        had_arc_through,
                        anchor_before,
                        anchor_target_before,
                        previous,
                        local,
                        target,
                        outcome.suppressed,
                    );
                    draft.remember(step);
                } else {
                    draft.cursor = Some(local);
                    draft.live_cues = outcome.cues;
                    draft.live_guides = outcome.guides;
                }
            }
            "sketch.input" => {
                draft.snap = None;
                let raw = out.result["value"].as_str().unwrap_or_default();
                if out.result["commit"].as_bool().unwrap_or(true) {
                    if draft.entering_depth() {
                        let depth = raw
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|v| v.is_finite() && *v > 0.)
                            .ok_or_else(|| refusal("enter a positive extrusion depth"))?;
                        draft.depth = depth;
                        return self.sketch_command("sketch.close", json!({}), policy);
                    }
                    let before = draft.step();
                    if let Err(error) =
                        draft.dimension_input(raw, tab.session.evaluated_parameters())
                    {
                        draft.restore(before);
                        return Err(error);
                    }
                    draft.remember(before);
                } else {
                    draft.freeform.typed = raw.trim().to_owned();
                    draft.frame_input(&mut tab.session);
                }
            }
            "sketch.tool" => {
                draft.select_tool(tool_name(out.result["tool"].as_str().unwrap_or("line"))?);
            }
            "sketch.set_depth" => {
                let d = out.result["depth"].as_f64().unwrap_or_default();
                if d <= 0. {
                    return Err(refusal("depth must be positive"));
                }
                draft.depth = d;
            }
            "sketch.undo_point" => return Ok(done(json!({"undone":draft.undo()}))),
            "sketch.move_vertex" => {
                let index = out.result["index"].as_u64().unwrap_or(u64::MAX) as usize;
                if draft.projected_vertices().contains(&index) {
                    return Err(refusal(format!(
                        "vertex {index} is driven by a projected edge"
                    )));
                }
                let step = draft.step();
                let point = draft
                    .points
                    .get_mut(index)
                    .ok_or_else(|| refusal("no vertex at that index"))?;
                *point = Point2::new(
                    out.result["x"].as_f64().unwrap_or_default(),
                    out.result["y"].as_f64().unwrap_or_default(),
                );
                if draft.dragging_vertex != Some(index) {
                    draft.remember(step);
                }
                if !draft.constraints.is_empty() {
                    draft.solve(Some(index));
                    draft.status = Some(draft.measure_constraints());
                }
            }
            "sketch.offset" => {
                let next = crate::session::sketch_constraints::offset_profile_loop(
                    &draft.points,
                    &draft.arcs,
                    out.result["distance"].as_f64().unwrap_or_default(),
                )
                .map_err(refusal)?;
                draft.remember(draft.step());
                (draft.points, draft.arcs) = next;
                draft.freeform.closed = true;
                draft.selected_segments.clear();
                draft.freeform.editing = None;
                draft.freeform.projection = None;
                draft.constraints.clear();
                draft.freeform.bindings.clear();
                draft.freeform.typed.clear();
                draft.status = Some(draft.measure_constraints());
            }
            "sketch.plane" => {
                if draft.face.is_some()
                    || draft.edit_id.is_some()
                    || !draft.points.is_empty()
                    || draft.anchor.is_some()
                {
                    return Err(refusal("only an empty, unhosted sketch can switch planes"));
                }
                let name = out.result["plane"].as_str().unwrap_or("xy");
                let plane = tab
                    .session
                    .resolve_plane_word(Some(name))
                    .map_err(refusal)?;
                draft.plane = plane;
                draft.plane_name = name.into();
                draft.offset = 0.;
                draft.cursor = None;
                tab.session.view_mut().camera_mut().look_normal_to(
                    world(plane.origin),
                    Vec3::new(
                        plane.normal.x as f32,
                        plane.normal.y as f32,
                        plane.normal.z as f32,
                    ),
                );
            }
            "sketch.close" => {
                if draft.points.len() < 2 || (draft.points.len() < 3 && draft.arcs.is_empty()) {
                    return Err(refusal(
                        "an outline needs three points before it can be a body",
                    ));
                }
                let had_constraints = draft
                    .edit_id
                    .as_deref()
                    .is_some_and(|id| !tab.session.sketch_constraints(id).is_empty());
                if !draft.constraints.is_empty() {
                    let report = draft.solve(None);
                    if report.status
                        == crate::session::sketch_constraints::ConstraintStatus::Inconsistent
                    {
                        return Err(refusal(format!(
                            "inconsistent sketch constraints {:?}",
                            report.conflicting_constraints
                        )));
                    }
                }
                let mut inference = draft.inference();
                if !draft.freeform.closed && draft.tool == "line" {
                    inference.infer_closing_edge();
                }
                let constraints = inference.constraints;
                let mut payload = json!({"points":draft.points.iter().map(|p|[p.x,p.y]).collect::<Vec<_>>(),
                    "arcs":draft.arcs.iter().map(|(i,p)|json!({"after":i,"through":[p.x,p.y]})).collect::<Vec<_>>(),
                    "plane":draft.plane_name,"at":draft.offset+draft.outward_sign*draft.depth*0.5,"below":draft.depth*0.5,"above":draft.depth*0.5});
                if let Some(id) = draft.edit_id.as_deref()
                    && let Some(recipe) = tab
                        .session
                        .document_feature(id)
                        .and_then(|f| f.recipe.as_ref())
                {
                    if let Some(at) = recipe.params.get("at") {
                        payload["at"] = at.clone();
                    }
                    if (draft.depth
                        - (recipe.params["below"].as_f64().unwrap_or(0.)
                            + recipe.params["above"].as_f64().unwrap_or(0.)))
                    .abs()
                        < 1e-6
                    {
                        for k in ["above", "below"] {
                            if let Some(v) = recipe.params.get(k) {
                                payload[k] = v.clone();
                            }
                        }
                    }
                }
                let mut copies = Vec::new();
                for (points, arcs) in &draft.freeform.copies {
                    if points.len() < 3 && !(points.len() == 2 && arcs.len() >= 2) {
                        continue;
                    }
                    let mut copy = payload.clone();
                    copy["points"] = json!(points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>());
                    copy["arcs"] = json!(
                        arcs.iter()
                            .map(|(after, p)| json!({"after":after,"through":[p.x,p.y]}))
                            .collect::<Vec<_>>()
                    );
                    copies.push(copy);
                }
                let bindings = draft.freeform.bindings.clone();
                let projections =
                    crate::session::projection::profile_anchors(&draft.points, &draft.links);
                let root = if let Some(id) = draft.edit_id.clone() {
                    let old = tab
                        .session
                        .document_feature(&id)
                        .and_then(|f| f.recipe.as_ref())
                        .ok_or_else(|| refusal("profile is no longer editable"))?
                        .params
                        .clone();
                    // doc.set_params updates editable keys in place. The stored host
                    // offset and feature's owned placement survive the update.
                    let mut edit = json!({});
                    for key in ["below", "above", "dimensions", "holes"] {
                        if let Some(value) = old.get(key) {
                            edit[key] = value.clone();
                        }
                    }
                    for key in ["points", "arcs", "plane"] {
                        edit[key] = payload[key].clone();
                    }
                    let (w, h) = crate::sketch_tools::points_span(&draft.points);
                    edit["width"] = json!(if projections.is_empty() { w } else { 0. });
                    edit["height"] = json!(if projections.is_empty() { h } else { 0. });
                    edit["projections"] = json!(projections);
                    let depth = old["above"].as_f64().unwrap_or_default()
                        + old["below"].as_f64().unwrap_or_default();
                    if (draft.depth - depth).abs() > 1e-6 {
                        edit["below"] = payload["below"].clone();
                        edit["above"] = payload["above"].clone();
                    }
                    ("doc.set_params", json!({"id":id,"params":edit}))
                } else {
                    if !projections.is_empty() {
                        payload["projections"] = json!(projections);
                    }
                    (cadio_model::commands::CREATE_PROFILE, payload)
                };
                let constraints =
                    (had_constraints || !constraints.is_empty()).then_some(constraints);
                let result = self.finish_profile(root, constraints, bindings, copies, policy)?;
                self.cancel_sketch();
                return Ok(result);
            }
            _ => {}
        }
        if matches!(id, "sketch.input" | "sketch.add")
            && !draft.freeform.construction
            && matches!(draft.tool.as_str(), "rect" | "circle")
            && draft.anchor.is_none()
            && !draft.points.is_empty()
        {
            return self.sketch_command("sketch.close", json!({}), policy);
        }
        if matches!(id, "sketch.set_depth" | "sketch.undo_point") {
            Ok(done(draft.info()))
        } else {
            Ok(out)
        }
    }
}
