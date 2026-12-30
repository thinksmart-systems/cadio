//! Logical window-space sketch geometry. Viewport images and GPU attachments never cross this boundary.
use super::live_inference::HudGuide;
use super::*;
pub(in crate::shell_nsh) type Path = Vec<[f32; 2]>;
#[derive(Default)]
pub(in crate::shell_nsh) struct Hud {
    pub(in crate::shell_nsh) contour: Path,
    pub(in crate::shell_nsh) reference: Vec<Path>,
    pub(in crate::shell_nsh) selected: Vec<Path>,
    pub(in crate::shell_nsh) vertices: Path,
    pub(in crate::shell_nsh) guides: Vec<HudGuide>,
    pub(in crate::shell_nsh) cursor: Option<[f32; 2]>,
    pub(in crate::shell_nsh) snapped: bool,
}
impl Draft {
    fn screen(&self, p: Point2, c: &CameraState, v: Viewport) -> Option<[f32; 2]> {
        let q = c
            .project(world(self.plane.point_at(p.x, p.y, 0.)), v)?
            .screen;
        Some([q.x, q.y])
    }
    fn segment_path(&self, i: usize, c: &CameraState, v: Viewport) -> Path {
        let Some((a, b)) = self.contour().segment_endpoints(i) else {
            return vec![];
        };
        let arc = self
            .arcs
            .iter()
            .filter_map(|&(n, p)| (n == i).then_some((0, p)))
            .collect::<Vec<_>>();
        freeform::sample_outline(&[self.points[a], self.points[b]], &arc, false)
            .into_iter()
            .filter_map(|p| self.screen(p, c, v))
            .collect()
    }
    pub(super) fn segment_at(
        &self,
        p: cadio_viewer::Point2,
        c: &CameraState,
        v: Viewport,
    ) -> Option<usize> {
        (0..self.contour().segment_count())
            .filter_map(|i| {
                let dist = self
                    .segment_path(i, c, v)
                    .windows(2)
                    .map(|pair| {
                        let [a, b] = [pair[0], pair[1]];
                        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                        let l = dx * dx + dy * dy;
                        let t = if l > 1e-8 {
                            (((p.x - a[0]) * dx + (p.y - a[1]) * dy) / l).clamp(0., 1.)
                        } else {
                            0.
                        };
                        (p.x - a[0] - t * dx).hypot(p.y - a[1] - t * dy)
                    })
                    .reduce(f32::min)?;
                (dist <= 8.).then_some((i, dist))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|x| x.0)
    }
    fn preview_corner(&self) -> Option<Point2> {
        if self.anchor.is_some()
            && self.freeform.editing.is_none()
            && matches!(self.tool.as_str(), "rect" | "center_rect")
            && !self.freeform.typed.is_empty()
        {
            let dims = parse_sketch_input(&self.freeform.typed).ok()?;
            return Some(self.typed_corner(self.anchor?, dims));
        }
        self.cursor
    }
    pub(in crate::shell_nsh) fn rectangle(&self) -> Option<(f64, f64)> {
        if self.entering_depth() {
            return Some(crate::sketch_tools::points_span(&self.points));
        }
        if let Some((w, h)) = self.initial_size(&self.freeform.typed) {
            return (w >= 0.05 && h >= 0.05).then_some((w, h));
        }
        if !matches!(self.tool.as_str(), "rect" | "center_rect") {
            return None;
        }
        let a = self.anchor?;
        let b = self.preview_corner()?;
        let k = if self.tool == "center_rect" { 2. } else { 1. };
        Some(((a.x - b.x).abs() * k, (a.y - b.y).abs() * k))
    }
    pub(in crate::shell_nsh) fn hud(&self, c: &CameraState, v: Viewport) -> Hud {
        let mut contour = self.outline(c, v);
        if let Some((w, h)) = self.initial_size(&self.freeform.typed)
            && w >= 0.05
            && h >= 0.05
            && let Ok(pts) =
                rectangle_points(Point2::new(-w / 2., -h / 2.), Point2::new(w / 2., h / 2.))
        {
            contour = pts
                .iter()
                .chain(pts.first())
                .filter_map(|&p| self.screen(p, c, v))
                .collect();
        } else if let (Some(a), Some(b)) = (self.anchor, self.preview_corner()) {
            let shape = match self.tool.as_str() {
                "rect" => rectangle_points(a, b).ok().map(|p| (p, vec![])),
                "center_rect" => rectangle_points(Point2::new(2. * a.x - b.x, 2. * a.y - b.y), b)
                    .ok()
                    .map(|p| (p, vec![])),
                "circle" => circle_profile(a, a.distance(b)).ok(),
                _ => None,
            };
            if let Some((pts, arcs)) = shape {
                contour = freeform::sample_outline(&pts, &arcs, true)
                    .into_iter()
                    .filter_map(|p| self.screen(p, c, v))
                    .collect();
            }
        }
        let mut selected = self
            .selected_segments
            .iter()
            .map(|&i| self.segment_path(i, c, v))
            .collect::<Vec<_>>();
        if let Some(link) = self.freeform.projection.and_then(|i| self.links.get(i)) {
            selected.push(
                link.points
                    .iter()
                    .filter_map(|&p| self.screen(p, c, v))
                    .collect(),
            );
        }
        Hud {
            contour,
            reference: self.reference_paths(c, v),
            selected,
            vertices: self
                .points
                .iter()
                .filter_map(|&p| self.screen(p, c, v))
                .collect(),
            guides: self.project_live_guides(c, v),
            cursor: self.cursor.and_then(|p| self.screen(p, c, v)),
            snapped: self.snap.is_some(),
        }
    }
    pub(in crate::shell_nsh) fn readout(&self) -> String {
        let Some(p) = self.cursor else {
            return String::new();
        };
        let mut s = format!(
            "{}  ({:.2}, {:.2})",
            self.plane_name.to_uppercase(),
            p.x,
            p.y
        );
        if !self.freeform.closed
            && let Some(prev) = self.points.last()
        {
            let a = (p.y - prev.y).atan2(p.x - prev.x).to_degrees();
            s.push_str(&format!("   {:.2} mm   {a:.1}°", prev.distance(p)));
        }
        s
    }
    pub(in crate::shell_nsh) fn telemetry(&self, which: &str) -> String {
        let r = self.status.as_ref();
        match which {
            "dof" if self.points.is_empty() => String::new(),
            "dof" => r.map(|r| format!("DOF {}", r.dof)).unwrap_or_default(),
            "state" => r
                .map(|r| crate::session::sketch_constraints::constraint_status_label(r.status))
                .unwrap_or("under_constrained")
                .into(),
            "status" if self.points.is_empty() => String::new(),
            "status" => r
                .map(|r| {
                    use crate::session::sketch_constraints::ConstraintStatus;
                    match r.status {
                        ConstraintStatus::UnderConstrained(_) => "Under-constrained".to_owned(),
                        _ => crate::sketch_tools::inference::status_text(r.status),
                    }
                })
                .unwrap_or_default(),
            "conflicts" if self.conflict() => {
                "Select a constraint to locate it, or undo the last change.".into()
            }
            "conflicts" => String::new(),
            _ => {
                if self.inference_suppressed {
                    "Free (Alt)".to_owned()
                } else {
                    self.snap
                        .map(|snap| snap.telemetry_label().to_owned())
                        .unwrap_or_default()
                }
            }
        }
    }
    pub(in crate::shell_nsh) fn dimension_label(
        &self,
        c: &CameraState,
        v: Viewport,
    ) -> Option<([f32; 2], String)> {
        let a = self.anchor.or_else(|| self.points.last().copied())?;
        let cursor = self.preview_corner()?;
        if let Some((width, height)) = self.rectangle() {
            return Some((
                self.screen(a.midpoint(cursor), c, v)?,
                format!("{width:.2} × {height:.2} mm"),
            ));
        }
        let len = a.distance(cursor);
        if len <= 1e-6 || self.freeform.closed {
            return None;
        }
        let text = if self.tool == "circle" && self.anchor.is_some() {
            format!("R {len:.2} mm")
        } else {
            format!("{len:.2} mm")
        };
        Some((self.screen(a.midpoint(cursor), c, v)?, text))
    }
    pub(in crate::shell_nsh) fn depth(&self) -> f64 {
        self.depth
    }
}

impl Draft {
    pub(in crate::shell_nsh) fn constraint_actions(&self) -> Vec<(&'static str, Value)> {
        let selected = &self.selected_segments;
        if !(1..=2).contains(&selected.len()) || self.freeform.editing.is_some() || self.conflict()
        {
            return vec![];
        }
        let last = selected[selected.len() - 1];
        let arc_count = selected
            .iter()
            .filter(|&&i| self.arcs.iter().any(|(n, _)| *n == i))
            .count();
        let pair = self.contour().segment_endpoints(last);
        let mut actions = vec![];
        for (name, kind) in [
            ("h", "horizontal"),
            ("v", "vertical"),
            ("dist", "distance"),
            ("radius", "radius"),
            ("parallel", "parallel"),
            ("perpendicular", "perpendicular"),
            ("eq", "equal"),
            ("fixed", "fixed"),
            ("concentric", "concentric"),
            ("tangent", "tangent"),
        ] {
            let applicable = match (selected.len(), arc_count) {
                (1, 0) => matches!(name, "h" | "v" | "dist" | "fixed"),
                (1, 1) => {
                    name == "radius" || (name == "concentric" && self.projected_circles.len() == 1)
                }
                (2, 0) => matches!(name, "parallel" | "perpendicular" | "eq"),
                (2, 1) => name == "tangent",
                (2, 2) => matches!(name, "concentric" | "eq"),
                _ => false,
            };
            if !applicable {
                continue;
            }
            let mut p = json!({"kind":kind});
            if let Some((a, b)) = pair {
                if kind == "distance" {
                    p["value"] = json!(self.points[a].distance(self.points[b]));
                }
                if kind == "fixed" {
                    p["vertex"] = json!(a);
                }
                if kind == "radius"
                    && let Some((_, through)) = self.arcs.iter().find(|(n, _)| *n == last)
                    && let Ok(cadio_model::Segment::Arc { radius, .. }) =
                        cadio_model::Segment::arc_through(self.points[a], *through, self.points[b])
                {
                    p["value"] = json!(radius);
                }
            }
            use crate::session::sketch_constraints::ConstraintKind as K;
            use crate::sketch_tools::constraints::{parse, same_constraint_target};
            if let Ok(candidate) = parse(&self.contour(), &p)
                && !self.constraints.iter().any(|c| {
                    let opposite = match c.kind {
                        K::Horizontal { segment } => K::Vertical { segment },
                        K::Vertical { segment } => K::Horizontal { segment },
                        K::Parallel { a, b } => K::Perpendicular { a, b },
                        K::Perpendicular { a, b } => K::Parallel { a, b },
                        _ => c.kind,
                    };
                    same_constraint_target(c.kind, candidate)
                        || same_constraint_target(opposite, candidate)
                })
            {
                actions.push((name, p));
            }
        }
        actions
    }
}

#[test]
fn typed_preview_keeps_the_requested_quadrant_and_reports_state_apart_from_snap() {
    let mut w = Workbench::new();
    w.call("sketch.begin", json!({"tool":"rect"})).unwrap();
    let mut d = w.sketch_draft().unwrap().clone();
    d.anchor = Some(Point2::new(0., 0.));
    d.freeform.typed = "8x4".into();
    d.snap = Some(crate::sketch_tools::SketchSnapKind::CloseLoop);
    assert_eq!(d.telemetry("state"), "under_constrained");
    for (x, y) in [(8., 4.), (-8., 4.), (8., -4.), (-8., -4.)] {
        d.cursor = Some(Point2::new(x, y));
        assert_eq!(d.preview_corner(), d.cursor);
        assert_eq!(d.rectangle(), Some((8., 4.)));
    }
}
