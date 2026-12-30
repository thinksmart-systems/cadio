//! Bridge between active `Draft` state, `sketch_tools::snap`, `sketch_tools::inference`,
//! host-face circular edge discovery, and screen-space HUD visual cue projection.

use super::{Draft, world};
use crate::session::{
    Session,
    sketch_constraints::{ProjectedReference, project_3d_circle_to_sketch},
};
use crate::sketch_tools::snap::{
    CircleCenterRef, CircleCenterSource, InferredSnapTarget, RefMidpoint, SnapContext, SnapGuide,
    SnapOutcome, resolve_sketch_snap,
};
use cadio_model::{Plane, Point2, Segment};
use cadio_viewer::{CameraState, SceneCurve, Viewport};

/// Projected screen-space visual guide for the active hover inference overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::shell_nsh) enum HudGuide {
    Line {
        from: [f32; 2],
        to: [f32; 2],
        secondary: bool,
    },
    ReferenceSegment {
        from: [f32; 2],
        to: [f32; 2],
    },
    PerpendicularCorner {
        corner: [f32; 2],
        leg_a: [f32; 2],
        leg_b: [f32; 2],
        tip: [f32; 2],
    },
    MidpointMarker {
        pos: [f32; 2],
    },
    CoincidentMarker {
        pos: [f32; 2],
    },
    ConcentricMarker {
        center: [f32; 2],
        radius_px: Option<f32>,
    },
}

/// Projected screen-space floating live constraint glyph badge (`H`, `V`, `●`, `△`, `⊥`, `∥`, `T`, `◎`).
#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct HudLiveCue {
    pub kind: &'static str,
    pub glyph: &'static str,
    pub label: &'static str,
    pub x: f32,
    pub y: f32,
    pub commits: bool,
}

/// Harvest circular edge centers (and radii) parallel to `plane` from a host body
/// when starting a sketch directly on a planar face, enabling instant Concentric (`◎`) snapping.
pub(super) fn harvest_host_face_circles(
    session: &Session,
    host_entity: &str,
    plane: Plane,
) -> (Vec<Point2>, Vec<f64>) {
    let py = plane.y_axis();
    let origin = [plane.origin.x, plane.origin.y, plane.origin.z];
    let u_axis = [plane.x_axis.x, plane.x_axis.y, plane.x_axis.z];
    let v_axis = [py.x, py.y, py.z];
    let mut centers: Vec<Point2> = Vec::new();
    let mut radii: Vec<f64> = Vec::new();

    for entity in session.scene() {
        if !entity.visible || entity.id.to_string() != host_entity {
            continue;
        }
        for curve in &entity.edges {
            if let SceneCurve::Arc {
                centre,
                normal,
                radius,
                ..
            } = *curve
                && let Some(ProjectedReference::ProjectedCircle { center, radius }) =
                    project_3d_circle_to_sketch(
                        origin,
                        u_axis,
                        v_axis,
                        [
                            f64::from(centre.x),
                            f64::from(centre.y),
                            f64::from(centre.z),
                        ],
                        [
                            f64::from(normal.x),
                            f64::from(normal.y),
                            f64::from(normal.z),
                        ],
                        f64::from(radius),
                    )
                && !centers
                    .iter()
                    .any(|existing| existing.distance(center) <= 1e-4)
            {
                centers.push(center);
                radii.push(radius);
            }
        }
    }
    (centers, radii)
}

impl Draft {
    fn project_screen(&self, q: Point2, camera: &CameraState, vp: Viewport) -> Option<(f32, f32)> {
        let p = camera
            .project(world(self.plane.point_at(q.x, q.y, 0.0)), vp)?
            .screen;
        Some((p.x, p.y))
    }

    fn px_per_unit(&self, at: Point2, camera: &CameraState, vp: Viewport) -> Option<f64> {
        let p0 = self.project_screen(at, camera, vp)?;
        let p1 = self.project_screen(Point2::new(at.x + 1.0, at.y), camera, vp)?;
        let d = f64::from((p1.0 - p0.0).hypot(p1.1 - p0.1));
        (d.is_finite() && d > 1e-4).then_some(d)
    }

    /// Resolve full snap, inferred constraint target, live badges, and visual guides for pointer input.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_pointer_snap(
        &self,
        raw: Point2,
        screen: (f32, f32),
        camera: &CameraState,
        vp: Viewport,
        shift: bool,
        alt: bool,
        grid_snap: bool,
    ) -> SnapOutcome {
        let project = |q: Point2| self.project_screen(q, camera, vp);
        let first_screen = if !self.freeform.closed && !self.freeform.construction {
            self.points.first().copied().and_then(project)
        } else {
            None
        };
        let origin_screen = project(Point2::new(0.0, 0.0));
        let px_per_unit = self.px_per_unit(raw, camera, vp);

        let mut ends: Vec<(Point2, Option<(f32, f32)>)> = Vec::new();
        let mut mids: Vec<RefMidpoint> = Vec::new();
        let mut segments: Vec<(Point2, Point2)> = Vec::new();
        let mut circle_centers: Vec<CircleCenterRef> = Vec::new();

        for &(a, b) in &self.freeform.lines {
            ends.push((a, project(a)));
            ends.push((b, project(b)));
            let mid = a.midpoint(b);
            mids.push((mid, project(mid), a, b));
            segments.push((a, b));
        }

        // Contour vertices & segments: exclude `points.last()` while extending an open polyline
        // so we never snap onto the point we are currently drawing FROM (zero-length segment),
        // and exclude `points[0]` when `points.len() < 3` (cannot close a 1- or 2-vertex line).
        let open_line = !self.freeform.closed && self.tool == "line" && !self.freeform.construction;
        let last_idx = self.points.len().checked_sub(1);
        for i in 0..self.points.len() {
            let a = self.points[i];
            let skip_endpoint =
                open_line && (Some(i) == last_idx || (i == 0 && self.points.len() < 3));
            if !skip_endpoint {
                ends.push((a, project(a)));
            }
            if let Some(&b) = self
                .points
                .get(i + 1)
                .or_else(|| self.freeform.closed.then(|| &self.points[0]))
                && !self.arcs.iter().any(|(after, _)| *after == i)
            {
                let mid = a.midpoint(b);
                mids.push((mid, project(mid), a, b));
                segments.push((a, b));
            }
        }

        // Existing sketch arcs provide Concentric (`◎`) center references when the active tool
        // keeps `self.arcs` intact (e.g., 3-point Arc in the same contour or construction circle).
        // Non-construction Circle replaces the contour via `install_loop`, discarding prior arcs,
        // so exclude `self.arcs` there to avoid dangling or self-targeting segment indices.
        let keep_existing_arcs = self.tool != "circle" || self.freeform.construction;
        if keep_existing_arcs {
            for &(after, through) in &self.arcs {
                if let Some((a_idx, b_idx)) = self.contour().segment_endpoints(after)
                    && let Ok(Segment::Arc { centre, radius, .. }) =
                        Segment::arc_through(self.points[a_idx], through, self.points[b_idx])
                    && !circle_centers
                        .iter()
                        .any(|c| c.center.distance(centre) <= 1e-4)
                {
                    circle_centers.push(CircleCenterRef {
                        center: centre,
                        screen: project(centre),
                        radius: Some(radius),
                        source: CircleCenterSource::SketchArc(after),
                    });
                }
            }
        }

        // Projected edges (and any circular arc centers captured during projection).
        for r in &self.projected_edges {
            for pts in r.points.windows(2) {
                let (a, b) = (pts[0], pts[1]);
                let mid = a.midpoint(b);
                ends.push((a, project(a)));
                ends.push((b, project(b)));
                mids.push((mid, project(mid), a, b));
                segments.push((a, b));
            }
        }

        // Projected circles (both explicit `Project` and auto-harvested host face circles).
        for (idx, &center) in self.projected_circles.iter().enumerate() {
            let radius = self.projected_circle_radii.get(idx).copied().or_else(|| {
                self.projected_edges.iter().find_map(|e| {
                    let (c, r) = e.arc_center?;
                    (c.distance(center) <= 1e-4).then_some(r)
                })
            });
            circle_centers.push(CircleCenterRef {
                center,
                screen: project(center),
                radius,
                source: CircleCenterSource::ProjectedCircle(idx),
            });
        }

        let points_slice = if self.freeform.construction {
            self.freeform.last.as_slice()
        } else {
            &self.points
        };
        let ctx = SnapContext {
            raw,
            screen,
            px_per_unit,
            origin_screen,
            first_screen,
            tool: self.tool.as_str(),
            anchor: self.anchor,
            arc_armed: self.freeform.armed,
            arc_through: self.freeform.through,
            construction: self.freeform.construction,
            contour_closed: self.freeform.closed,
            auto_constrain: self.auto_constrain,
            shift,
            alt,
            grid_snap,
            points: points_slice,
            arcs: &self.arcs,
            ref_endpoints: &ends,
            ref_midpoints: &mids,
            ref_segments: &segments,
            circle_centers: &circle_centers,
            plane_snap_tol: 0.2,
        };
        resolve_sketch_snap(&ctx)
    }

    /// Commit inferred constraints after a pointer `sketch.add` mutation across all sketch tools.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn commit_inferred_for_pointer_add(
        &mut self,
        tool_before: &str,
        was_arc_armed: bool,
        had_arc_through: bool,
        anchor_before: Option<Point2>,
        anchor_target_before: Option<InferredSnapTarget>,
        previous_points: usize,
        added_point: Point2,
        target: Option<InferredSnapTarget>,
        suppressed: bool,
    ) {
        if suppressed || self.freeform.construction || !self.auto_constrain {
            return;
        }
        let mut inference = self.inference();
        let before_count = inference.constraints.len();

        match tool_before {
            "line" if was_arc_armed && had_arc_through && self.points.len() > previous_points => {
                // Completed a 3-point arc segment `(previous_points - 1) -> previous_points`.
                inference.apply_inferred_snap_constraints(
                    previous_points.checked_sub(1),
                    previous_points,
                    target,
                );
            }
            "line" if !was_arc_armed && self.points.len() > previous_points => {
                inference.apply_inferred_snap_constraints(
                    previous_points.checked_sub(1),
                    previous_points,
                    target,
                );
            }
            "rect" | "center_rect"
                if anchor_before.is_some() && self.anchor.is_none() && self.points.len() == 4 =>
            {
                if let Some(anchor_pt) = anchor_before {
                    inference.apply_rectangle_inferred_constraints(
                        anchor_pt,
                        anchor_target_before,
                        added_point,
                        target,
                        tool_before == "center_rect",
                    );
                }
            }
            "circle"
                if anchor_before.is_some() && self.anchor.is_none() && !self.arcs.is_empty() =>
            {
                inference.apply_circle_inferred_constraints(anchor_target_before);
            }
            _ => {}
        }

        if inference.constraints.len() != before_count {
            self.constraints = inference.constraints;
            self.solve(None);
        }
    }

    /// Project live hover snap guides into logical screen coordinates for `controls/sketch::paint`.
    pub(super) fn project_live_guides(&self, camera: &CameraState, vp: Viewport) -> Vec<HudGuide> {
        let proj = |p: Point2| -> Option<[f32; 2]> {
            let q = camera
                .project(world(self.plane.point_at(p.x, p.y, 0.0)), vp)?
                .screen;
            Some([q.x, q.y])
        };
        let mut out = Vec::with_capacity(self.live_guides.len());
        for &guide in &self.live_guides {
            match guide {
                SnapGuide::Line {
                    from,
                    to,
                    secondary,
                } => {
                    if let (Some(a), Some(b)) = (proj(from), proj(to)) {
                        out.push(HudGuide::Line {
                            from: a,
                            to: b,
                            secondary,
                        });
                    }
                }
                SnapGuide::ReferenceSegment { from, to } => {
                    if let (Some(a), Some(b)) = (proj(from), proj(to)) {
                        out.push(HudGuide::ReferenceSegment { from: a, to: b });
                    }
                }
                SnapGuide::PerpendicularCorner {
                    corner,
                    dir_a,
                    dir_b,
                } => {
                    let ppu = self.px_per_unit(corner, camera, vp).unwrap_or(10.0);
                    let leg = (9.0 / ppu).clamp(0.15, 4.0);
                    let pa = Point2::new(corner.x + dir_a.x * leg, corner.y + dir_a.y * leg);
                    let pb = Point2::new(corner.x + dir_b.x * leg, corner.y + dir_b.y * leg);
                    let pt = Point2::new(pa.x + dir_b.x * leg, pa.y + dir_b.y * leg);
                    if let (Some(c), Some(la), Some(lb), Some(tip)) =
                        (proj(corner), proj(pa), proj(pb), proj(pt))
                    {
                        out.push(HudGuide::PerpendicularCorner {
                            corner: c,
                            leg_a: la,
                            leg_b: lb,
                            tip,
                        });
                    }
                }
                SnapGuide::MidpointMarker { pos } => {
                    if let Some(p) = proj(pos) {
                        out.push(HudGuide::MidpointMarker { pos: p });
                    }
                }
                SnapGuide::CoincidentMarker { pos } => {
                    if let Some(p) = proj(pos) {
                        out.push(HudGuide::CoincidentMarker { pos: p });
                    }
                }
                SnapGuide::ConcentricMarker { center, radius } => {
                    if let Some(c) = proj(center) {
                        let radius_px = radius.and_then(|r| {
                            let edge = proj(Point2::new(center.x + r, center.y))?;
                            Some((edge[0] - c[0]).hypot(edge[1] - c[1]))
                        });
                        out.push(HudGuide::ConcentricMarker {
                            center: c,
                            radius_px,
                        });
                    }
                }
            }
        }
        out
    }

    /// Project live hover constraint badges into logical screen coordinates for `controls/sketch::overlay`.
    pub(in crate::shell_nsh) fn live_cue_badges(
        &self,
        camera: &CameraState,
        vp: Viewport,
    ) -> Vec<HudLiveCue> {
        let mut out = Vec::with_capacity(self.live_cues.len());
        for cue in &self.live_cues {
            if let Some(pt) = camera.project(
                world(self.plane.point_at(cue.anchor.x, cue.anchor.y, 0.0)),
                vp,
            ) {
                out.push(HudLiveCue {
                    kind: cue.kind,
                    glyph: cue.glyph,
                    label: cue.label,
                    x: pt.screen.x,
                    y: pt.screen.y,
                    commits: cue.commits,
                });
            }
        }
        out
    }
}
