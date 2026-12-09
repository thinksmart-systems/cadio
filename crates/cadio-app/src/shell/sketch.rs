//! Enhanced interactive sketch workflow: planar face hosting, re-edit on host plane,
//! Line/Rectangle/CenterRect/Slot/Circle tools, construction lines, closed-loop parallel offset,
//! scene edge projection, lightweight 2D geometric constraints with iterative projection solver,
//! on-canvas dimension & constraint glyphs, and direct keyboard numeric entry.

use gpui_kit::component::Sizable as _;
use gpui_kit::{
    App, Context, Div, FontWeight, KeyDownEvent, MouseButton, Pixels, Point, Stateful, div,
    prelude::*, px,
};
use serde_json::{Value, json};

use cadio_viewer::{CameraState, Projection, SceneCurve, Vec3, Viewport};

use crate::handles::{named, named_command, named_div};
use crate::theme::Tokens;

use super::sketch_constraints::{
    self, ArcTarget, ConstraintKind, ConstraintStatus, ProfileLoop, SketchConstraint, SolveReport,
};
#[allow(unused_imports)]
pub use super::sketch_constraints::{
    ProjectedReference, mirror_points_across_line, project_3d_circle_to_sketch,
    project_3d_line_to_sketch, trim_segment_at_intersections,
};
use super::{Outcome, Shell, SketchHudData, icon};

/// The depths a person asks for most, in the order the sketch bar offers them.
pub(super) const SKETCH_DEPTHS: [f32; 4] = [5.0, 10.0, 20.0, 40.0];

/// The depth after this one, so the button always says what pressing it will do.
pub(super) fn next_depth(current: f32) -> f32 {
    SKETCH_DEPTHS
        .iter()
        .position(|depth| (depth - current).abs() < 1e-3)
        .map(|index| SKETCH_DEPTHS[(index + 1) % SKETCH_DEPTHS.len()])
        .unwrap_or(SKETCH_DEPTHS[0])
}

/// Active snap category while drawing on a sketch plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SketchSnapKind {
    CloseLoop,
    Endpoint,
    Midpoint,
    Origin,
    Horizontal,
    Vertical,
    Parallel,
    Perpendicular,
    Tangent,
    Coincident,
    Grid,
}

/// Active drawing tool while sketching on a plane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SketchTool {
    #[default]
    Line,
    Rectangle,
    Circle,
    CenterRect,
    Slot,
    Trim,
    Mirror,
}

impl SketchTool {
    pub fn parse(word: &str) -> Result<Self, String> {
        match word.trim().to_ascii_lowercase().as_str() {
            "line" | "polyline" => Ok(Self::Line),
            "rect" | "rectangle" => Ok(Self::Rectangle),
            "circle" => Ok(Self::Circle),
            "center_rect" | "center-rect" | "centerrect" | "center_rectangle" => {
                Ok(Self::CenterRect)
            }
            "slot" => Ok(Self::Slot),
            "trim" => Ok(Self::Trim),
            "mirror" => Ok(Self::Mirror),
            other => Err(format!(
                "`{other}` is not a sketch tool; write line, rect, circle, center_rect, slot, trim or mirror"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Line => "line",
            Self::Rectangle => "rect",
            Self::Circle => "circle",
            Self::CenterRect => "center_rect",
            Self::Slot => "slot",
            Self::Trim => "trim",
            Self::Mirror => "mirror",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Line => "Line",
            Self::Rectangle => "Rect",
            Self::Circle => "Circle",
            Self::CenterRect => "CenterRect",
            Self::Slot => "Slot",
            Self::Trim => "Trim",
            Self::Mirror => "Mirror",
        }
    }
}

/// Parsed numeric entry from the sketch keyboard buffer or `sketch.input`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum SketchInputValue {
    Single(f64),
    Pair(f64, f64),
}

pub(super) fn parse_sketch_input(raw: &str) -> Result<SketchInputValue, String> {
    let parts: Vec<&str> = raw
        .trim()
        .split(|c: char| c == ',' || c == 'x' || c == 'X' || c.is_ascii_whitespace())
        .filter(|s| !s.is_empty())
        .collect();
    match parts.as_slice() {
        [one] => {
            let v = one.parse::<f64>().map_err(|_| {
                format!("`{one}` is not a finite number; write `12`, `12, 8` or `8x4`")
            })?;
            if !v.is_finite() {
                return Err(format!("`{one}` must be a finite number"));
            }
            Ok(SketchInputValue::Single(v))
        }
        [a, b] => {
            let x = a.parse::<f64>().map_err(|_| {
                format!("`{a}` is not a finite number; write `12`, `12, 8` or `8x4`")
            })?;
            let y = b.parse::<f64>().map_err(|_| {
                format!("`{b}` is not a finite number; write `12`, `12, 8` or `8x4`")
            })?;
            if !x.is_finite() || !y.is_finite() {
                return Err("sketch numeric values must be finite".to_owned());
            }
            Ok(SketchInputValue::Pair(x, y))
        }
        _ => Err("expected a number like `12` or pair like `12, 8` or `8x4`".to_owned()),
    }
}

/// Expand two opposite corners on the sketch plane into a CCW 4-corner rectangle.
pub(super) fn rectangle_points(
    a: cadio_model::Point2,
    b: cadio_model::Point2,
) -> Result<Vec<cadio_model::Point2>, String> {
    let w = (a.x - b.x).abs();
    let h = (a.y - b.y).abs();
    if w < 0.05 || h < 0.05 || !w.is_finite() || !h.is_finite() {
        return Err("rectangle needs width and height of at least 0.05".to_owned());
    }
    let (min_x, max_x) = (a.x.min(b.x), a.x.max(b.x));
    let (min_y, max_y) = (a.y.min(b.y), a.y.max(b.y));
    Ok(vec![
        cadio_model::Point2::new(min_x, min_y),
        cadio_model::Point2::new(max_x, min_y),
        cadio_model::Point2::new(max_x, max_y),
        cadio_model::Point2::new(min_x, max_y),
    ])
}

/// Expand center and radius into 2 CCW antipodal vertices (at 45° and 225°) plus 2
/// semicircle arc through points (135° and 315°), keeping `Session::span_of` symmetric
/// and bypassing `check_loop` non-adjacent same-circle checks (`count == 2`).
pub(super) fn circle_profile(
    center: cadio_model::Point2,
    radius: f64,
) -> Result<ProfileLoop, String> {
    if !radius.is_finite() || radius < 0.05 {
        return Err("circle radius must be at least 0.05".to_owned());
    }
    let d = radius * std::f64::consts::FRAC_1_SQRT_2;
    let pts = vec![
        cadio_model::Point2::new(center.x + d, center.y + d),
        cadio_model::Point2::new(center.x - d, center.y - d),
    ];
    let arcs = vec![
        (0, cadio_model::Point2::new(center.x - d, center.y + d)),
        (1, cadio_model::Point2::new(center.x + d, center.y - d)),
    ];
    Ok((pts, arcs))
}

pub(super) fn canonical_plane(plane_name: &str, offset: f64) -> Option<cadio_model::Plane> {
    let canon = cadio_model::commands::plane(Some(plane_name)).ok()?;
    Some(cadio_model::Plane {
        origin: canon.origin + canon.normal * offset,
        ..canon
    })
}

pub(super) fn clean_sketch_zero(value: f64) -> f64 {
    if value == 0.0 { 0.0 } else { value }
}

pub(super) fn snap_badge(snap: SketchSnapKind) -> &'static str {
    match snap {
        SketchSnapKind::CloseLoop => "CLOSE",
        SketchSnapKind::Endpoint => "END",
        SketchSnapKind::Midpoint => "MID",
        SketchSnapKind::Origin => "ORIGIN",
        SketchSnapKind::Horizontal => "H",
        SketchSnapKind::Vertical => "V",
        SketchSnapKind::Parallel => "∥",
        SketchSnapKind::Perpendicular => "⊥",
        SketchSnapKind::Tangent => "TAN",
        SketchSnapKind::Coincident => "COINC",
        SketchSnapKind::Grid => "GRID",
    }
}

/// Specific geometric target inferred from an active snap for auto-constraint persistence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum InferredSnapTarget {
    Horizontal,
    Vertical,
    Parallel { ref_segment: usize },
    Perpendicular { ref_segment: usize },
    Tangent { arc_segment: usize },
    Midpoint(cadio_model::Point2),
    Coincident(cadio_model::Point2),
}

/// Resolve a raw sketch-plane `(u, v)` coordinate against deterministic snap targets.
pub fn resolve_sketch_snap(
    raw: cadio_model::Point2,
    screen: (f32, f32),
    first_screen: Option<(f32, f32)>,
    points: &[cadio_model::Point2],
    arc_armed: bool,
    shift: bool,
    grid_snap: bool,
) -> (cadio_model::Point2, Option<SketchSnapKind>) {
    resolve_sketch_snap_with_refs(
        raw,
        screen,
        first_screen,
        points,
        arc_armed,
        shift,
        grid_snap,
        &[],
        &[],
        0.2,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_sketch_snap_with_refs(
    raw: cadio_model::Point2,
    screen: (f32, f32),
    first_screen: Option<(f32, f32)>,
    points: &[cadio_model::Point2],
    arc_armed: bool,
    shift: bool,
    grid_snap: bool,
    ref_endpoints: &[(cadio_model::Point2, Option<(f32, f32)>)],
    ref_midpoints: &[(cadio_model::Point2, Option<(f32, f32)>)],
    plane_snap_tol: f64,
) -> (cadio_model::Point2, Option<SketchSnapKind>) {
    let quantize = |value: f64| {
        let rounded = if grid_snap {
            value.round()
        } else {
            (value * 10.0).round() / 10.0
        };
        clean_sketch_zero(rounded)
    };

    if !arc_armed
        && points.len() >= 3
        && let Some((fx, fy)) = first_screen
        && (fx - screen.0).hypot(fy - screen.1) <= 12.0
    {
        return (points[0], Some(SketchSnapKind::CloseLoop));
    }

    let find_best_ref = |refs: &[(cadio_model::Point2, Option<(f32, f32)>)]| {
        let mut best: Option<(f64, cadio_model::Point2)> = None;
        for &(pt, pt_screen) in refs {
            let screen_hit =
                pt_screen.is_some_and(|(sx, sy)| (sx - screen.0).hypot(sy - screen.1) <= 10.0);
            let plane_dist = pt.distance(raw);
            if screen_hit || plane_dist <= plane_snap_tol {
                let score = pt_screen
                    .map(|(sx, sy)| f64::from((sx - screen.0).hypot(sy - screen.1)))
                    .unwrap_or(plane_dist * 50.0);
                if best.is_none_or(|(best_score, _)| score < best_score) {
                    best = Some((score, pt));
                }
            }
        }
        best.map(|(_, pt)| {
            cadio_model::Point2::new(clean_sketch_zero(pt.x), clean_sketch_zero(pt.y))
        })
    };

    if let Some(hit) = find_best_ref(ref_endpoints) {
        return (hit, Some(SketchSnapKind::Endpoint));
    }

    if let Some(hit) = find_best_ref(ref_midpoints) {
        return (hit, Some(SketchSnapKind::Midpoint));
    }

    if raw.x.hypot(raw.y) <= 0.15 {
        return (
            cadio_model::Point2::new(0.0, 0.0),
            Some(SketchSnapKind::Origin),
        );
    }

    if !arc_armed
        && let Some(prev) = points.last().copied()
        && (raw.x - prev.x).hypot(raw.y - prev.y) >= 0.2
    {
        let dx = raw.x - prev.x;
        let dy = raw.y - prev.y;
        if shift {
            if dy.abs() <= dx.abs() {
                return (
                    cadio_model::Point2::new(quantize(raw.x), clean_sketch_zero(prev.y)),
                    Some(SketchSnapKind::Horizontal),
                );
            }
            return (
                cadio_model::Point2::new(clean_sketch_zero(prev.x), quantize(raw.y)),
                Some(SketchSnapKind::Vertical),
            );
        }
        if dy.abs() <= 0.08 && dx.abs() > 0.08 {
            return (
                cadio_model::Point2::new(quantize(raw.x), clean_sketch_zero(prev.y)),
                Some(SketchSnapKind::Horizontal),
            );
        }
        if dx.abs() <= 0.08 && dy.abs() > 0.08 {
            return (
                cadio_model::Point2::new(clean_sketch_zero(prev.x), quantize(raw.y)),
                Some(SketchSnapKind::Vertical),
            );
        }
    }

    if grid_snap {
        return (
            cadio_model::Point2::new(
                clean_sketch_zero(raw.x.round()),
                clean_sketch_zero(raw.y.round()),
            ),
            Some(SketchSnapKind::Grid),
        );
    }

    (
        cadio_model::Point2::new(
            clean_sketch_zero((raw.x * 10.0).round() / 10.0),
            clean_sketch_zero((raw.y * 10.0).round() / 10.0),
        ),
        None,
    )
}

fn clean_point(pt: cadio_model::Point2) -> cadio_model::Point2 {
    cadio_model::Point2::new(clean_sketch_zero(pt.x), clean_sketch_zero(pt.y))
}

fn snap_round_dir_point(
    prev: cadio_model::Point2,
    dir: cadio_model::Point2,
    along: f64,
) -> cadio_model::Point2 {
    clean_point(cadio_model::Point2::new(
        prev.x + dir.x * along,
        prev.y + dir.y * along,
    ))
}

fn arc_tangent_at_end(
    from: cadio_model::Point2,
    through: cadio_model::Point2,
    to: cadio_model::Point2,
) -> Option<cadio_model::Point2> {
    let seg = cadio_model::Segment::arc_through(from, through, to).ok()?;
    let cadio_model::Segment::Arc { centre, turn, .. } = seg else {
        return None;
    };
    let rx = to.x - centre.x;
    let ry = to.y - centre.y;
    let r_len = rx.hypot(ry);
    if !r_len.is_finite() || r_len <= 1e-9 {
        return None;
    }
    let ux = rx / r_len;
    let uy = ry / r_len;
    Some(match turn {
        cadio_model::Turn::Ccw => cadio_model::Point2::new(-uy, ux),
        cadio_model::Turn::Cw => cadio_model::Point2::new(uy, -ux),
    })
}

fn project_point_onto_segment_interior(
    pt: cadio_model::Point2,
    a: cadio_model::Point2,
    b: cadio_model::Point2,
) -> Option<(f64, cadio_model::Point2)> {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if !len_sq.is_finite() || len_sq <= 1e-9 {
        return None;
    }
    let t = ((pt.x - a.x) * dx + (pt.y - a.y) * dy) / len_sq;
    if !(0.05..=0.95).contains(&t) {
        return None;
    }
    let proj = cadio_model::Point2::new(a.x + dx * t, a.y + dy * t);
    Some((pt.distance(proj), clean_point(proj)))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_sketch_snap_detailed(
    raw: cadio_model::Point2,
    screen: (f32, f32),
    first_screen: Option<(f32, f32)>,
    points: &[cadio_model::Point2],
    arcs: &[(usize, cadio_model::Point2)],
    arc_armed: bool,
    suppress_segment_snap: bool,
    shift: bool,
    grid_snap: bool,
    ref_endpoints: &[(cadio_model::Point2, Option<(f32, f32)>)],
    ref_midpoints: &[(cadio_model::Point2, Option<(f32, f32)>)],
    ref_segments: &[(cadio_model::Point2, cadio_model::Point2)],
    plane_snap_tol: f64,
) -> (
    cadio_model::Point2,
    Option<SketchSnapKind>,
    Option<InferredSnapTarget>,
) {
    let (base_pt, base_kind) = resolve_sketch_snap_with_refs(
        raw,
        screen,
        first_screen,
        points,
        suppress_segment_snap,
        shift,
        grid_snap,
        ref_endpoints,
        ref_midpoints,
        plane_snap_tol,
    );

    match base_kind {
        Some(SketchSnapKind::CloseLoop) => {
            return (
                base_pt,
                Some(SketchSnapKind::CloseLoop),
                Some(InferredSnapTarget::Coincident(base_pt)),
            );
        }
        Some(SketchSnapKind::Endpoint) => {
            return (
                base_pt,
                Some(SketchSnapKind::Endpoint),
                Some(InferredSnapTarget::Coincident(base_pt)),
            );
        }
        Some(SketchSnapKind::Midpoint) => {
            return (
                base_pt,
                Some(SketchSnapKind::Midpoint),
                Some(InferredSnapTarget::Midpoint(base_pt)),
            );
        }
        Some(SketchSnapKind::Origin) => {
            return (base_pt, Some(SketchSnapKind::Origin), None);
        }
        Some(SketchSnapKind::Horizontal) => {
            let refined = if !suppress_segment_snap
                && points.len() >= 3
                && let Some(first) = points.first().copied()
                && (raw.x - first.x).abs() <= 0.08
            {
                cadio_model::Point2::new(clean_sketch_zero(first.x), base_pt.y)
            } else {
                base_pt
            };
            return (
                refined,
                Some(SketchSnapKind::Horizontal),
                Some(InferredSnapTarget::Horizontal),
            );
        }
        Some(SketchSnapKind::Vertical) => {
            let refined = if !suppress_segment_snap
                && points.len() >= 3
                && let Some(first) = points.first().copied()
                && (raw.y - first.y).abs() <= 0.08
            {
                cadio_model::Point2::new(base_pt.x, clean_sketch_zero(first.y))
            } else {
                base_pt
            };
            return (
                refined,
                Some(SketchSnapKind::Vertical),
                Some(InferredSnapTarget::Vertical),
            );
        }
        _ => {}
    }

    let dir_tol = 0.08_f64.min(plane_snap_tol);
    if !arc_armed
        && !suppress_segment_snap
        && !shift
        && let Some(prev) = points.last().copied()
        && prev.distance(raw) >= 0.2
    {
        let dx = raw.x - prev.x;
        let dy = raw.y - prev.y;

        // Tangent snap leaving an immediately preceding arc segment.
        if points.len() >= 2 {
            let prev_seg = points.len() - 2;
            if let Some(&(_, through)) = arcs.iter().find(|(after, _)| *after == prev_seg)
                && let Some(tan_dir) = arc_tangent_at_end(points[prev_seg], through, prev)
            {
                let perp_dist = (dx * tan_dir.y - dy * tan_dir.x).abs();
                let along = dx * tan_dir.x + dy * tan_dir.y;
                if perp_dist <= dir_tol && along.abs() >= 0.2 {
                    return (
                        snap_round_dir_point(prev, tan_dir, along),
                        Some(SketchSnapKind::Tangent),
                        Some(InferredSnapTarget::Tangent {
                            arc_segment: prev_seg,
                        }),
                    );
                }
            }
        }

        // Perpendicular and Parallel snaps relative to non-axis-aligned prior straight segments.
        if points.len() >= 2 {
            for seg_idx in (0..=(points.len() - 2)).rev() {
                if arcs.iter().any(|(after, _)| *after == seg_idx) {
                    continue;
                }
                let a = points[seg_idx];
                let b = points[seg_idx + 1];
                let sdx = b.x - a.x;
                let sdy = b.y - a.y;
                let slen = sdx.hypot(sdy);
                if !slen.is_finite() || slen <= 1e-6 {
                    continue;
                }
                let u = cadio_model::Point2::new(sdx / slen, sdy / slen);
                if u.x.abs() < 1e-4 || u.y.abs() < 1e-4 {
                    continue;
                }
                let n = cadio_model::Point2::new(-u.y, u.x);
                let perp_err = (dx * u.x + dy * u.y).abs();
                let along_perp = dx * n.x + dy * n.y;
                if perp_err <= dir_tol && along_perp.abs() >= 0.2 {
                    return (
                        snap_round_dir_point(prev, n, along_perp),
                        Some(SketchSnapKind::Perpendicular),
                        Some(InferredSnapTarget::Perpendicular {
                            ref_segment: seg_idx,
                        }),
                    );
                }
                let par_err = (dx * u.y - dy * u.x).abs();
                let along_par = dx * u.x + dy * u.y;
                if par_err <= dir_tol && along_par.abs() >= 0.2 {
                    return (
                        snap_round_dir_point(prev, u, along_par),
                        Some(SketchSnapKind::Parallel),
                        Some(InferredSnapTarget::Parallel {
                            ref_segment: seg_idx,
                        }),
                    );
                }
            }
        }
    }

    // Coincident point-on-segment snap against projected or construction reference lines.
    let mut best_coinc: Option<(f64, cadio_model::Point2)> = None;
    for &(a, b) in ref_segments {
        if let Some((dist, proj)) = project_point_onto_segment_interior(raw, a, b)
            && dist <= dir_tol
            && best_coinc.is_none_or(|(best_d, _)| dist < best_d)
        {
            best_coinc = Some((dist, proj));
        }
    }
    if let Some((_, proj)) = best_coinc {
        return (
            proj,
            Some(SketchSnapKind::Coincident),
            Some(InferredSnapTarget::Coincident(proj)),
        );
    }

    (base_pt, base_kind, None)
}

#[derive(Clone, Debug)]
pub(super) struct SketchFaceHost {
    pub label: String,
    pub face_offset: f64,
    pub outward_sign: f64,
    pub origin: cadio_model::Point3,
    pub normal: cadio_model::Vector3,
}

#[derive(Clone, Debug)]
pub(super) struct SketchEditTarget {
    pub id: String,
    pub original_below: f64,
    pub original_above: f64,
    pub holes: Vec<Value>,
    pub dimensions: Vec<Value>,
}

#[derive(Clone, Debug)]
pub(super) struct SketchUndoSnapshot {
    pub points: Vec<cadio_model::Point2>,
    pub arcs: Vec<(usize, cadio_model::Point2)>,
    pub contour_closed: bool,
    pub constraints: Vec<SketchConstraint>,
    pub pending_constraint_bindings: std::collections::BTreeMap<usize, String>,
    pub construction_lines: Vec<ConstructionSegment>,
    pub splines: Vec<cadio_model::SketchSpline>,
    pub extra_contours: Vec<ProfileLoop>,
    pub projected_edge_links: Vec<cadio_model::ProjectedEdgeLink>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ConstructionSegment {
    pub from: cadio_model::Point2,
    pub to: cadio_model::Point2,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ProjectedEdgeRef {
    pub points: Vec<cadio_model::Point2>,
    pub arc_center: Option<(cadio_model::Point2, f64)>,
}

/// An outline being drawn or re-edited: points on a plane or selected planar face,
/// active tool, construction/projected references, 2D constraints, live numeric buffer,
/// and saved pre-sketch camera for clean exit restoration.
#[derive(Clone, Debug)]
pub(super) struct Sketch {
    pub plane: cadio_model::Plane,
    pub plane_name: String,
    pub plane_offset: f64,
    pub face_host: Option<SketchFaceHost>,
    pub edit_target: Option<SketchEditTarget>,
    pub tool: SketchTool,
    pub points: Vec<cadio_model::Point2>,
    /// The segments that bulge: the index of the point the arc starts at, and a point it
    /// passes through.
    pub arcs: Vec<(usize, cadio_model::Point2)>,
    /// True once a closed contour is populated (`sketch.edit`, `CenterRect`, `Slot`, `offset`).
    pub contour_closed: bool,
    /// Temporary step anchors while placing `Rectangle`, `CenterRect`, `Circle`, `Slot`,
    /// or chaining `construction_mode` lines.
    pub tool_anchors: Vec<cadio_model::Point2>,
    /// Whether the next click is an arc's through point rather than a new point.
    pub arc_armed: bool,
    pub depth: f32,
    /// Live resolved plane cursor `(u, v)` under the pointer, if any.
    pub cursor: Option<cadio_model::Point2>,
    /// Active snap kind for the live cursor, if snapped.
    pub snap: Option<SketchSnapKind>,
    /// Whether 1 mm grid snapping is enabled.
    pub grid_snap: bool,
    /// Whether active snaps automatically persist inferred 2D sketch constraints.
    pub auto_constrain: bool,
    /// Pending inferred snap target for the live cursor, if any.
    pub pending_snap_target: Option<InferredSnapTarget>,
    /// Whether drawn geometry goes to dashed construction segments excluded from extrusion.
    pub construction_mode: bool,
    pub construction_lines: Vec<ConstructionSegment>,
    pub projected_edges: Vec<ProjectedEdgeRef>,
    pub projected_circles: Vec<cadio_model::Point2>,
    pub projected_edge_links: Vec<cadio_model::ProjectedEdgeLink>,
    pub splines: Vec<cadio_model::SketchSpline>,
    pub extra_contours: Vec<ProfileLoop>,
    pub selected_segments: Vec<usize>,
    pub constraints: Vec<SketchConstraint>,
    pub solve_report: SolveReport,
    pub undo_snapshots: Vec<SketchUndoSnapshot>,
    /// Formula expressions (`=<expr>`) attached to constraint indices, persisted as `! bind` on `sketch.close`.
    pub pending_constraint_bindings: std::collections::BTreeMap<usize, String>,
    /// Pending numeric keystrokes typed directly on the canvas before pressing Enter.
    pub typed: String,
    /// Active `Distance` constraint index being edited via `typed`.
    pub editing_constraint: Option<usize>,
    /// Whether the next typed digit replaces the prefilled `typed` buffer.
    pub typed_replace: bool,
    /// Camera saved before entering sketch mode, restored on close or cancel.
    pub previous_camera: Option<CameraState>,
}

impl Sketch {
    pub(super) fn new(
        plane_name: String,
        plane_offset: f64,
        depth: f32,
        grid_snap: bool,
        tool: SketchTool,
        face_host: Option<SketchFaceHost>,
        previous_camera: Option<CameraState>,
    ) -> Option<Self> {
        let plane = canonical_plane(&plane_name, plane_offset)?;
        Some(Self {
            plane,
            plane_name,
            plane_offset,
            face_host,
            edit_target: None,
            tool,
            points: Vec::new(),
            arcs: Vec::new(),
            contour_closed: false,
            tool_anchors: Vec::new(),
            arc_armed: false,
            depth,
            cursor: None,
            snap: None,
            grid_snap,
            auto_constrain: true,
            pending_snap_target: None,
            construction_mode: false,
            construction_lines: Vec::new(),
            projected_edges: Vec::new(),
            projected_circles: Vec::new(),
            projected_edge_links: Vec::new(),
            splines: Vec::new(),
            extra_contours: Vec::new(),
            selected_segments: Vec::new(),
            constraints: Vec::new(),
            solve_report: SolveReport {
                status: ConstraintStatus::UnderConstrained(0),
                dof: 0,
                rank: 0,
                iterations: 0,
                residual: 0.0,
                conflicting_constraints: Vec::new(),
            },
            undo_snapshots: Vec::new(),
            pending_constraint_bindings: std::collections::BTreeMap::new(),
            typed: String::new(),
            editing_constraint: None,
            typed_replace: false,
            previous_camera,
        })
    }

    pub(super) fn lift(&self, point: cadio_model::Point2) -> Vec3 {
        let world = self.plane.point_at(point.x, point.y, 0.0);
        Vec3::new(world.x as f32, world.y as f32, world.z as f32)
    }

    pub(super) fn segment_count(&self) -> usize {
        if self.points.len() < 2 {
            0
        } else if self.points.len() == 2 && self.arcs.is_empty() {
            1
        } else {
            self.points.len()
        }
    }

    pub(super) fn segment_endpoints(&self, segment: usize) -> Option<(usize, usize)> {
        let count = self.segment_count();
        if segment >= count {
            return None;
        }
        Some((segment, (segment + 1) % self.points.len()))
    }

    pub(super) fn segment_length(&self, segment: usize) -> Option<f64> {
        let (a, b) = self.segment_endpoints(segment)?;
        let len = self.points[a].distance(self.points[b]);
        (len.is_finite() && len > 1e-6).then_some(len)
    }

    pub(super) fn re_solve(&mut self, pinned: Option<usize>) {
        self.solve_report = sketch_constraints::solve_constraints(
            &mut self.points,
            &mut self.arcs,
            &self.constraints,
            &[],
            pinned,
        );
    }

    pub(super) fn constraint_status_text(&self) -> String {
        match self.solve_report.status {
            ConstraintStatus::OverConstrained => "Over-constrained".to_owned(),
            ConstraintStatus::FullyConstrained => "Fully constrained".to_owned(),
            ConstraintStatus::UnderConstrained(dof) => format!("Under-constrained ({dof} DOF)"),
        }
    }

    /// The live inference cue under the cursor as one word, which the overlay and the status bar
    /// both read so a person sees the same cue in both places.
    pub(super) fn snap_preview(&self) -> Option<&'static str> {
        Some(match self.snap? {
            SketchSnapKind::CloseLoop => "close_loop",
            SketchSnapKind::Endpoint => "endpoint",
            SketchSnapKind::Midpoint => "midpoint",
            SketchSnapKind::Origin => "origin",
            SketchSnapKind::Horizontal => "horizontal",
            SketchSnapKind::Vertical => "vertical",
            SketchSnapKind::Parallel => "parallel",
            SketchSnapKind::Perpendicular => "perpendicular",
            SketchSnapKind::Tangent => "tangent",
            SketchSnapKind::Coincident => "coincident",
            SketchSnapKind::Grid => "grid",
        })
    }

    pub(super) fn auto_constrain_badge(&self) -> &'static str {
        if self.auto_constrain {
            "Auto ●"
        } else {
            "Auto off"
        }
    }

    fn is_vertex_fixed(&self, vertex: usize) -> bool {
        self.constraints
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

    pub(super) fn try_push_auto_constraint(&mut self, kind: ConstraintKind) -> bool {
        if !self.auto_constrain {
            return false;
        }
        if sketch_constraints::validate_constraint(
            kind,
            &self.points,
            &self.arcs,
            &self.projected_circles,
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
        let mut trial_pts = self.points.clone();
        let mut trial_arcs = self.arcs.clone();
        let report = sketch_constraints::solve_constraints(
            &mut trial_pts,
            &mut trial_arcs,
            &trial_constraints,
            &[],
            None,
        );
        if matches!(report.status, ConstraintStatus::OverConstrained) {
            return false;
        }
        self.constraints.push(SketchConstraint::new(kind));
        true
    }

    pub(super) fn apply_inferred_snap_constraints(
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
                if new_idx < self.points.len() {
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

    fn sample_segment_world(&self, index: usize, to: cadio_model::Point2, out: &mut Vec<Vec3>) {
        let from = self.points[index];
        let through = self
            .arcs
            .iter()
            .find(|(after, _)| *after == index)
            .map(|(_, through)| *through);
        let Some(through) = through else {
            return;
        };
        let Ok(arc) = cadio_model::Segment::arc_through(from, through, to) else {
            return;
        };
        let sweep = arc.sweep();
        let cadio_model::Segment::Arc { centre, radius, .. } = arc else {
            return;
        };
        let a0 = (from.y - centre.y).atan2(from.x - centre.x);
        for step in 1..16 {
            let angle = a0 + sweep * f64::from(step) / 16.0;
            out.push(self.lift(cadio_model::Point2::new(
                centre.x + radius * angle.cos(),
                centre.y + radius * angle.sin(),
            )));
        }
    }

    /// The outline as it stands, sampled for the preview: a line per gap, an arc through its
    /// own three points where one is named, closed back to vertex 0 when `contour_closed`.
    pub(super) fn preview(&self) -> Vec<Vec3> {
        if !matches!(
            self.tool,
            SketchTool::Line | SketchTool::Trim | SketchTool::Mirror
        ) && !self.contour_closed
        {
            return Vec::new();
        }
        let count = self.points.len();
        if count == 0 {
            return Vec::new();
        }
        let mut run: Vec<Vec3> = Vec::new();
        for index in 0..count {
            run.push(self.lift(self.points[index]));
            let next_pt = if index + 1 < count {
                Some(self.points[index + 1])
            } else if self.contour_closed && count >= 2 {
                Some(self.points[0])
            } else {
                None
            };
            if let Some(to) = next_pt {
                self.sample_segment_world(index, to, &mut run);
            }
        }
        if self.contour_closed && count >= 2 {
            run.push(self.lift(self.points[0]));
        }
        run
    }

    /// Closed preview loop for interactive Rectangle, CenterRect, Slot, or Circle placement.
    pub(super) fn preview_loop(&self) -> Vec<Vec3> {
        let Some(cur) = self.cursor else {
            return Vec::new();
        };
        match self.tool {
            SketchTool::Line => Vec::new(),
            SketchTool::Rectangle => {
                let Some(anchor) = self.tool_anchors.first().copied() else {
                    return Vec::new();
                };
                rectangle_points(anchor, cur)
                    .map(|corners| corners.into_iter().map(|pt| self.lift(pt)).collect())
                    .unwrap_or_default()
            }
            SketchTool::CenterRect => {
                let Some(center) = self.tool_anchors.first().copied() else {
                    return Vec::new();
                };
                let hx = (cur.x - center.x).abs();
                let hy = (cur.y - center.y).abs();
                sketch_constraints::center_rect_points(center, hx, hy)
                    .map(|corners| corners.into_iter().map(|pt| self.lift(pt)).collect())
                    .unwrap_or_default()
            }
            SketchTool::Circle => {
                let Some(anchor) = self.tool_anchors.first().copied() else {
                    return Vec::new();
                };
                let radius = anchor.distance(cur);
                if !radius.is_finite() || radius < 0.05 {
                    return Vec::new();
                }
                const STEPS: usize = 48;
                (0..STEPS)
                    .map(|step| {
                        let angle = std::f64::consts::TAU * (step as f64 / STEPS as f64);
                        self.lift(cadio_model::Point2::new(
                            anchor.x + radius * angle.cos(),
                            anchor.y + radius * angle.sin(),
                        ))
                    })
                    .collect()
            }
            SketchTool::Trim | SketchTool::Mirror => Vec::new(),
            SketchTool::Slot => {
                if self.tool_anchors.len() < 2 {
                    return Vec::new();
                }
                let a = self.tool_anchors[0];
                let b = self.tool_anchors[1];
                let Some(r) = slot_radius_from_point(a, b, cur) else {
                    return Vec::new();
                };
                let Ok((pts, arcs)) = sketch_constraints::slot_profile(a, b, r) else {
                    return Vec::new();
                };
                sample_loop_world(self, &pts, &arcs)
            }
        }
    }

    /// Live on-canvas dimension text and plane anchor point for active segment/shape.
    pub(super) fn canvas_dimension(&self, unit: &str) -> Option<(String, cadio_model::Point2)> {
        let cur = self.cursor?;
        match self.tool {
            SketchTool::Line => {
                let anchor = if self.construction_mode {
                    self.tool_anchors.last().copied()?
                } else if !self.contour_closed {
                    self.points.last().copied()?
                } else {
                    return None;
                };
                let dx = cur.x - anchor.x;
                let dy = cur.y - anchor.y;
                let len = dx.hypot(dy);
                if len < 1e-4 {
                    return None;
                }
                let deg = clean_sketch_zero(dy.atan2(dx).to_degrees());
                let mid = anchor.midpoint(cur);
                Some((format!("{len:.2} {unit} · {deg:.0}°"), mid))
            }
            SketchTool::Rectangle => {
                let anchor = self.tool_anchors.first().copied()?;
                let w = (cur.x - anchor.x).abs();
                let h = (cur.y - anchor.y).abs();
                if w < 1e-4 && h < 1e-4 {
                    return None;
                }
                let mid = cadio_model::Point2::new((anchor.x + cur.x) * 0.5, cur.y.max(anchor.y));
                Some((format!("{w:.2} × {h:.2} {unit}"), mid))
            }
            SketchTool::CenterRect => {
                let center = self.tool_anchors.first().copied()?;
                let w = 2.0 * (cur.x - center.x).abs();
                let h = 2.0 * (cur.y - center.y).abs();
                if w < 1e-4 && h < 1e-4 {
                    return None;
                }
                let mid = cadio_model::Point2::new(center.x, center.y + h * 0.5);
                Some((format!("{w:.2} × {h:.2} {unit}"), mid))
            }
            SketchTool::Circle => {
                let anchor = self.tool_anchors.first().copied()?;
                let r = anchor.distance(cur);
                if r < 1e-4 {
                    return None;
                }
                let d = r * 2.0;
                let mid = anchor.midpoint(cur);
                Some((format!("R {r:.2} · Ø{d:.2} {unit}"), mid))
            }
            SketchTool::Trim | SketchTool::Mirror => None,
            SketchTool::Slot => {
                let a = self.tool_anchors.first().copied()?;
                if let Some(b) = self.tool_anchors.get(1).copied() {
                    let len = a.distance(b);
                    let r = slot_radius_from_point(a, b, cur).unwrap_or(0.0);
                    Some((format!("L {len:.2} · R {r:.2} {unit}"), a.midpoint(b)))
                } else {
                    let len = a.distance(cur);
                    if len < 1e-4 {
                        return None;
                    }
                    Some((format!("L {len:.2} {unit}"), a.midpoint(cur)))
                }
            }
        }
    }

    pub(super) fn hud_data(&self) -> SketchHudData {
        let vertices: Vec<Vec3> = self.points.iter().copied().map(|p| self.lift(p)).collect();
        let anchor_dots: Vec<Vec3> = self
            .tool_anchors
            .iter()
            .copied()
            .map(|p| self.lift(p))
            .collect();
        let last = if self.construction_mode {
            (self.tool == SketchTool::Line)
                .then(|| self.tool_anchors.last().copied().map(|p| self.lift(p)))
                .flatten()
        } else if self.tool == SketchTool::Line && !self.contour_closed {
            self.points.last().copied().map(|p| self.lift(p))
        } else if self.tool == SketchTool::Slot && self.tool_anchors.len() == 1 {
            self.tool_anchors.first().copied().map(|p| self.lift(p))
        } else {
            None
        };
        let cursor = self.cursor.map(|p| self.lift(p));
        let aligned_from = match self.snap {
            Some(
                SketchSnapKind::Horizontal
                | SketchSnapKind::Vertical
                | SketchSnapKind::Parallel
                | SketchSnapKind::Perpendicular
                | SketchSnapKind::Tangent,
            ) => last,
            Some(SketchSnapKind::Origin) => Some(self.lift(cadio_model::Point2::new(0.0, 0.0))),
            Some(SketchSnapKind::CloseLoop) => vertices.first().copied(),
            _ => None,
        };
        let construction_segments = self
            .construction_lines
            .iter()
            .map(|seg| (self.lift(seg.from), self.lift(seg.to)))
            .collect();
        let projected_segments = self
            .projected_edges
            .iter()
            .map(|edge| edge.points.iter().copied().map(|p| self.lift(p)).collect())
            .collect();
        let spline_curves: Vec<Vec<Vec3>> = self
            .splines
            .iter()
            .map(|spline| {
                spline
                    .sample(32)
                    .into_iter()
                    .map(|p| self.lift(p))
                    .collect()
            })
            .collect();
        let extra_contours: Vec<Vec<Vec3>> = self
            .extra_contours
            .iter()
            .filter(|(pts, _)| pts.len() >= 2)
            .map(|(pts, arcs)| sample_loop_world(self, pts, arcs))
            .collect();
        let mut selected_segments = Vec::new();
        for &seg_idx in &self.selected_segments {
            if let Some((a, b)) = self.segment_endpoints(seg_idx) {
                let mut pts = vec![self.lift(self.points[a])];
                self.sample_segment_world(a, self.points[b], &mut pts);
                pts.push(self.lift(self.points[b]));
                selected_segments.push(pts);
            }
        }
        SketchHudData {
            vertices,
            anchor_dots,
            cursor,
            last,
            snap: self.snap,
            aligned_from,
            preview_loop: self.preview_loop(),
            construction_segments,
            projected_segments,
            spline_curves,
            extra_contours,
            selected_segments,
        }
    }

    fn reference_snap_targets(
        &self,
        skip_vertex: Option<usize>,
    ) -> (Vec<cadio_model::Point2>, Vec<cadio_model::Point2>) {
        let mut endpoints = Vec::new();
        let mut midpoints = Vec::new();
        for seg in &self.construction_lines {
            endpoints.push(seg.from);
            endpoints.push(seg.to);
            midpoints.push(seg.from.midpoint(seg.to));
        }
        for edge in &self.projected_edges {
            if let Some(&first) = edge.points.first() {
                endpoints.push(first);
            }
            if let Some(&last) = edge.points.last()
                && edge.points.len() > 1
            {
                endpoints.push(last);
            }
            if edge.points.len() == 2 {
                midpoints.push(edge.points[0].midpoint(edge.points[1]));
            } else if edge.points.len() > 2 {
                midpoints.push(edge.points[edge.points.len() / 2]);
            }
        }
        for &center in &self.projected_circles {
            endpoints.push(center);
        }
        if self.contour_closed {
            for (idx, &pt) in self.points.iter().enumerate() {
                if Some(idx) != skip_vertex {
                    endpoints.push(pt);
                }
            }
        }
        (endpoints, midpoints)
    }

    fn reference_snap_segments(&self) -> Vec<(cadio_model::Point2, cadio_model::Point2)> {
        let mut out = Vec::new();
        for seg in &self.construction_lines {
            out.push((seg.from, seg.to));
        }
        for edge in &self.projected_edges {
            for pair in edge.points.windows(2) {
                out.push((pair[0], pair[1]));
            }
        }
        out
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

        self.push_undo_snapshot();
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

    pub(super) fn push_undo_snapshot(&mut self) {
        self.undo_snapshots.push(SketchUndoSnapshot {
            points: self.points.clone(),
            arcs: self.arcs.clone(),
            contour_closed: self.contour_closed,
            constraints: self.constraints.clone(),
            pending_constraint_bindings: self.pending_constraint_bindings.clone(),
            construction_lines: self.construction_lines.clone(),
            splines: self.splines.clone(),
            extra_contours: self.extra_contours.clone(),
            projected_edge_links: self.projected_edge_links.clone(),
        });
    }
}

fn apply_sketch_pattern<F>(
    sketch: &mut Sketch,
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
        sketch.push_undo_snapshot();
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

    sketch.push_undo_snapshot();
    sketch.extra_contours.extend(new_contours);
    sketch.splines.extend(new_splines);
    sketch.construction_lines.extend(new_construction);
    Ok(copies)
}

fn slot_radius_from_point(
    a: cadio_model::Point2,
    b: cadio_model::Point2,
    pt: cadio_model::Point2,
) -> Option<f64> {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = dx.hypot(dy);
    if !len.is_finite() || len < 0.05 {
        return None;
    }
    let ux = dx / len;
    let uy = dy / len;
    let rx = pt.x - a.x;
    let ry = pt.y - a.y;
    let perp = (rx * uy - ry * ux).abs();
    Some(clean_sketch_zero(perp))
}

fn sample_loop_world(
    sketch: &Sketch,
    pts: &[cadio_model::Point2],
    arcs: &[(usize, cadio_model::Point2)],
) -> Vec<Vec3> {
    let count = pts.len();
    let mut out = Vec::new();
    for index in 0..count {
        let from = pts[index];
        let to = pts[(index + 1) % count];
        out.push(sketch.lift(from));
        if let Some((_, through)) = arcs.iter().find(|(after, _)| *after == index)
            && let Ok(cadio_model::Segment::Arc { centre, radius, .. }) =
                cadio_model::Segment::arc_through(from, *through, to)
            && let Ok(seg) = cadio_model::Segment::arc_through(from, *through, to)
        {
            let sweep = seg.sweep();
            let a0 = (from.y - centre.y).atan2(from.x - centre.x);
            for step in 1..16 {
                let angle = a0 + sweep * f64::from(step) / 16.0;
                out.push(sketch.lift(cadio_model::Point2::new(
                    centre.x + radius * angle.cos(),
                    centre.y + radius * angle.sin(),
                )));
            }
        }
    }
    out
}

fn points_span(points: &[cadio_model::Point2]) -> (f64, f64) {
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for point in points {
        low[0] = low[0].min(point.x);
        low[1] = low[1].min(point.y);
        high[0] = high[0].max(point.x);
        high[1] = high[1].max(point.y);
    }
    if low[0].is_finite() && high[0].is_finite() {
        ((high[0] - low[0]).max(0.1), (high[1] - low[1]).max(0.1))
    } else {
        (1.0, 1.0)
    }
}

fn resolve_segment_pair(
    sketch: &Sketch,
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

pub(super) fn constraint_kind_name(kind: ConstraintKind) -> &'static str {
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
    }
}

fn same_constraint_target(existing: ConstraintKind, incoming: ConstraintKind) -> bool {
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
        _ => false,
    }
}

fn projected_segments_match(a: &[cadio_model::Point2], b: &[cadio_model::Point2]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let close = |p: cadio_model::Point2, q: cadio_model::Point2| p.distance(q) <= 1e-4;
    if a.iter().zip(b.iter()).all(|(&p, &q)| close(p, q)) {
        return true;
    }
    a.iter().zip(b.iter().rev()).all(|(&p, &q)| close(p, q))
}

fn append_construction_loop(
    sketch: &mut Sketch,
    pts: &[cadio_model::Point2],
    arcs: &[(usize, cadio_model::Point2)],
) {
    let count = pts.len();
    for i in 0..count {
        let from = pts[i];
        let to = pts[(i + 1) % count];
        if let Some((_, through)) = arcs.iter().find(|(after, _)| *after == i)
            && let Ok(seg) = cadio_model::Segment::arc_through(from, *through, to)
            && let cadio_model::Segment::Arc { centre, radius, .. } = seg
        {
            let sweep = seg.sweep();
            let a0 = (from.y - centre.y).atan2(from.x - centre.x);
            let mut prev = from;
            for step in 1..=12 {
                let angle = a0 + sweep * f64::from(step) / 12.0;
                let next = cadio_model::Point2::new(
                    centre.x + radius * angle.cos(),
                    centre.y + radius * angle.sin(),
                );
                sketch.construction_lines.push(ConstructionSegment {
                    from: prev,
                    to: next,
                });
                prev = next;
            }
        } else {
            sketch
                .construction_lines
                .push(ConstructionSegment { from, to });
        }
    }
}

impl Shell {
    pub(super) fn enter_sketch_from_command(
        &mut self,
        result: &serde_json::Value,
        arc_first: bool,
    ) {
        let plane_name = result
            .get("plane")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("xy")
            .to_owned();
        let depth = result
            .get("depth")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(10.0) as f32;
        let tool = result
            .get("tool")
            .and_then(serde_json::Value::as_str)
            .and_then(|word| SketchTool::parse(word).ok())
            .unwrap_or(SketchTool::Line);
        let face_host = if result
            .get("face")
            .and_then(serde_json::Value::as_str)
            .is_some()
        {
            self.session
                .selected_planar_face_target()
                .ok()
                .flatten()
                .map(|target| SketchFaceHost {
                    label: format!("Face {}#{}", target.entity, target.face_index),
                    face_offset: target.face_offset,
                    outward_sign: target.outward_sign,
                    origin: target.origin,
                    normal: target.normal,
                })
        } else {
            None
        };
        let plane_offset = face_host.as_ref().map(|h| h.face_offset).unwrap_or(0.0);
        let prev_camera = self
            .sketch
            .as_ref()
            .and_then(|s| s.previous_camera)
            .unwrap_or_else(|| *self.session.view().camera());
        self.sketch = Sketch::new(
            plane_name,
            plane_offset,
            depth,
            self.sketch_grid_snap,
            tool,
            face_host,
            Some(prev_camera),
        );
        if let Some(sketch) = self.sketch.as_mut() {
            sketch.auto_constrain = self.sketch_auto_constrain;
            if arc_first {
                sketch.tool = SketchTool::Line;
                sketch.arc_armed = true;
            }
        }
        self.viewport_menu = None;
        self.align_camera_to_sketch();
    }

    pub(super) fn enter_sketch_edit(&mut self, id: &str, result: &Value) -> Result<(), String> {
        let feature = self
            .session
            .features()
            .iter()
            .find(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?
            .clone();
        let recipe = feature
            .recipe
            .as_ref()
            .ok_or_else(|| format!("`{id}` is fixture geometry and cannot be edited"))?;
        let plane_name = result
            .get("plane")
            .and_then(Value::as_str)
            .unwrap_or("xy")
            .to_owned();
        let at = result.get("at").and_then(Value::as_f64).unwrap_or(0.0);
        let original_below = recipe
            .params
            .get("below")
            .and_then(Value::as_f64)
            .unwrap_or(1.0);
        let original_above = recipe
            .params
            .get("above")
            .and_then(Value::as_f64)
            .unwrap_or(1.0);
        let depth = result
            .get("depth")
            .and_then(Value::as_f64)
            .unwrap_or(original_below + original_above) as f32;
        let points: Vec<cadio_model::Point2> = result
            .get("points")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|item| {
                        let pair = item.as_array()?;
                        Some(cadio_model::Point2::new(
                            pair.first()?.as_f64()?,
                            pair.get(1)?.as_f64()?,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let arcs: Vec<(usize, cadio_model::Point2)> = result
            .get("arcs")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|item| {
                        let after = item.get("after")?.as_u64()? as usize;
                        let through = item.get("through")?.as_array()?;
                        Some((
                            after,
                            cadio_model::Point2::new(
                                through.first()?.as_f64()?,
                                through.get(1)?.as_f64()?,
                            ),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let holes = recipe
            .params
            .get("holes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let dimensions = recipe
            .params
            .get("dimensions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let prev_camera = self
            .sketch
            .as_ref()
            .and_then(|s| s.previous_camera)
            .unwrap_or_else(|| *self.session.view().camera());

        let target = SketchEditTarget {
            id: id.to_owned(),
            original_below,
            original_above,
            holes,
            dimensions,
        };
        let mut sketch = Sketch::new(
            plane_name,
            at,
            depth,
            self.sketch_grid_snap,
            SketchTool::Line,
            None,
            Some(prev_camera),
        )
        .ok_or_else(|| "invalid sketch plane".to_owned())?;
        sketch.auto_constrain = self.sketch_auto_constrain;
        sketch.edit_target = Some(target);
        sketch.points = points;
        sketch.arcs = arcs;
        sketch.contour_closed = true;
        sketch.constraints = self
            .session
            .sketch_constraints(id)
            .iter()
            .copied()
            .filter(|c| {
                sketch_constraints::validate_persisted_constraint(
                    c.kind,
                    &sketch.points,
                    &sketch.arcs,
                )
                .is_ok()
            })
            .collect();
        sketch.re_solve(None);

        self.sketch = Some(sketch);
        self.viewport_menu = None;
        self.tree_menu = None;
        self.align_camera_to_sketch();
        Ok(())
    }

    pub(super) fn align_camera_to_sketch(&mut self) {
        let Some(sketch) = self.sketch.as_ref() else {
            return;
        };
        let (target, normal) = match &sketch.face_host {
            Some(host) => (
                Vec3::new(
                    host.origin.x as f32,
                    host.origin.y as f32,
                    host.origin.z as f32,
                ),
                Vec3::new(
                    host.normal.x as f32,
                    host.normal.y as f32,
                    host.normal.z as f32,
                ),
            ),
            None => {
                let target_pt = if sketch.edit_target.is_some() && !sketch.points.is_empty() {
                    let (mut lo_x, mut hi_x) = (f64::INFINITY, f64::NEG_INFINITY);
                    let (mut lo_y, mut hi_y) = (f64::INFINITY, f64::NEG_INFINITY);
                    for p in &sketch.points {
                        lo_x = lo_x.min(p.x);
                        hi_x = hi_x.max(p.x);
                        lo_y = lo_y.min(p.y);
                        hi_y = hi_y.max(p.y);
                    }
                    sketch.lift(cadio_model::Point2::new(
                        (lo_x + hi_x) * 0.5,
                        (lo_y + hi_y) * 0.5,
                    ))
                } else {
                    Vec3::new(
                        sketch.plane.origin.x as f32,
                        sketch.plane.origin.y as f32,
                        sketch.plane.origin.z as f32,
                    )
                };
                (
                    target_pt,
                    Vec3::new(
                        sketch.plane.normal.x as f32,
                        sketch.plane.normal.y as f32,
                        sketch.plane.normal.z as f32,
                    ),
                )
            }
        };
        let cam = self.session.view_mut().camera_mut();
        cam.set_projection(Projection::Orthographic);
        cam.look_normal_to(target, normal);
        self.fitted = None;
        self.needs_fit = false;
        self.sync_gpu_render_state();
    }

    pub(super) fn cancel_sketch(&mut self) {
        if let Some(sketch) = self.sketch.take()
            && let Some(prev) = sketch.previous_camera
        {
            *self.session.view_mut().camera_mut() = prev;
            self.needs_fit = false;
            self.sync_gpu_render_state();
        }
    }

    pub(super) fn switch_sketch_plane(&mut self, plane_name: &str) -> Result<(), String> {
        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
        if sketch.face_host.is_some() || sketch.edit_target.is_some() {
            return Err("cannot switch plane while editing or sketching on a host face".to_owned());
        }
        if !sketch.points.is_empty() || !sketch.tool_anchors.is_empty() {
            return Err("cannot switch plane after points have been placed".to_owned());
        }
        let next = canonical_plane(plane_name, 0.0)
            .ok_or_else(|| format!("`{plane_name}` is not a plane; write xy, xz or yz"))?;
        sketch.plane_name = plane_name.to_owned();
        sketch.plane = next;
        sketch.plane_offset = 0.0;
        sketch.cursor = None;
        sketch.snap = None;
        sketch.typed.clear();
        self.align_camera_to_sketch();
        Ok(())
    }

    pub(super) fn set_sketch_tool(&mut self, tool: SketchTool) {
        if let Some(sketch) = self.sketch.as_mut() {
            sketch.tool = tool;
            sketch.arc_armed = false;
            sketch.snap = None;
            sketch.tool_anchors.clear();
            sketch.editing_constraint = None;
            sketch.typed_replace = false;
        }
    }

    pub(super) fn sketch_undo_point(&mut self) -> bool {
        let Some(sketch) = self.sketch.as_mut() else {
            return false;
        };
        if !sketch.typed.is_empty() {
            sketch.typed.pop();
            sketch.typed_replace = false;
            return true;
        }
        if sketch.arc_armed {
            sketch.arc_armed = false;
            return true;
        }
        if sketch.tool_anchors.pop().is_some() {
            sketch.snap = None;
            return true;
        }
        if sketch.construction_mode && sketch.construction_lines.pop().is_some() {
            sketch.snap = None;
            return true;
        }
        if let Some(snapshot) = sketch.undo_snapshots.pop() {
            sketch.points = snapshot.points;
            sketch.arcs = snapshot.arcs;
            sketch.contour_closed = snapshot.contour_closed;
            sketch.constraints = snapshot.constraints;
            sketch.pending_constraint_bindings = snapshot.pending_constraint_bindings;
            sketch.construction_lines = snapshot.construction_lines;
            sketch.splines = snapshot.splines;
            sketch.extra_contours = snapshot.extra_contours;
            sketch.projected_edge_links = snapshot.projected_edge_links;
            sketch.selected_segments.clear();
            sketch.snap = None;
            sketch.re_solve(None);
            return true;
        }
        if let Some(last_idx) = sketch.points.len().checked_sub(1)
            && sketch.arcs.iter().any(|(after, _)| *after == last_idx)
        {
            sketch.arcs.retain(|(after, _)| *after != last_idx);
            sketch.re_solve(None);
            return true;
        }
        if sketch.points.pop().is_some() {
            let max_after = sketch.points.len().saturating_sub(1);
            sketch.arcs.retain(|(after, _)| *after < max_after);
            sketch.contour_closed = false;
            sketch.selected_segments.clear();
            sketch.snap = None;
            sketch.re_solve(None);
            return true;
        }
        false
    }

    pub(super) fn sketch_first_screen(&self) -> Option<(f32, f32)> {
        let sketch = self.sketch.as_ref()?;
        let first = sketch.points.first()?;
        let (width, height) = self.painted.get();
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let camera = *self.session.view().camera();
        let projected = camera.project(sketch.lift(*first), Viewport::new(width, height))?;
        Some((projected.screen.x, projected.screen.y))
    }

    pub(super) fn resolve_sketch_plane_at_ex(
        &self,
        x: f32,
        y: f32,
        shift: bool,
        allow_close_loop: bool,
        skip_vertex: Option<usize>,
    ) -> Option<(cadio_model::Point2, Option<SketchSnapKind>)> {
        self.resolve_sketch_plane_detailed(x, y, shift, allow_close_loop, skip_vertex)
            .map(|(pt, kind, _)| (pt, kind))
    }

    pub(super) fn resolve_sketch_plane_detailed(
        &self,
        x: f32,
        y: f32,
        shift: bool,
        allow_close_loop: bool,
        skip_vertex: Option<usize>,
    ) -> Option<(
        cadio_model::Point2,
        Option<SketchSnapKind>,
        Option<InferredSnapTarget>,
    )> {
        let (width, height) = self.painted.get();
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let sketch = self.sketch.as_ref()?;
        let plane = sketch.plane;
        let camera = *self.session.view().camera();
        let viewport = Viewport::new(width, height);
        let origin = Vec3::new(
            plane.origin.x as f32,
            plane.origin.y as f32,
            plane.origin.z as f32,
        );
        let normal = Vec3::new(
            plane.normal.x as f32,
            plane.normal.y as f32,
            plane.normal.z as f32,
        );
        let hit = camera.on_plane(cadio_viewer::Point2::new(x, y), viewport, origin, normal)?;
        let world = cadio_model::Point3::new(hit.x as f64, hit.y as f64, hit.z as f64);
        let raw = plane.to_2d(world);
        if !raw.x.is_finite() || !raw.y.is_finite() {
            return None;
        }
        let first_screen =
            if allow_close_loop && !sketch.contour_closed && !sketch.construction_mode {
                self.sketch_first_screen()
            } else {
                None
            };
        let (ref_pts, ref_mids) = sketch.reference_snap_targets(skip_vertex);
        let project_refs =
            |pts: Vec<cadio_model::Point2>| -> Vec<(cadio_model::Point2, Option<(f32, f32)>)> {
                pts.into_iter()
                    .map(|p| {
                        let s = camera
                            .project(sketch.lift(p), viewport)
                            .map(|pr| (pr.screen.x, pr.screen.y));
                        (p, s)
                    })
                    .collect()
            };
        let end_refs = project_refs(ref_pts);
        let mid_refs = project_refs(ref_mids);
        let ref_segs = sketch.reference_snap_segments();
        let snap_pts = if sketch.construction_mode {
            &sketch.tool_anchors[..]
        } else {
            &sketch.points[..]
        };
        let suppress_segment_snap = sketch.arc_armed
            || sketch.tool != SketchTool::Line
            || (sketch.contour_closed && !sketch.construction_mode);
        Some(resolve_sketch_snap_detailed(
            raw,
            (x, y),
            first_screen,
            snap_pts,
            &sketch.arcs,
            sketch.arc_armed,
            suppress_segment_snap,
            shift,
            sketch.grid_snap,
            &end_refs,
            &mid_refs,
            &ref_segs,
            0.2,
        ))
    }

    pub(super) fn sketch_hover_at(&mut self, x: f32, y: f32, shift: bool) -> bool {
        let (width, height) = self.painted.get();
        let next = if (0.0..=width).contains(&x) && (0.0..=height).contains(&y) {
            self.resolve_sketch_plane_detailed(x, y, shift, true, None)
        } else {
            None
        };
        let (next_cursor, next_snap, next_target) = match next {
            Some((pt, snap, target)) => (Some(pt), snap, target),
            None => (None, None, None),
        };
        if let Some(sketch) = self.sketch.as_mut()
            && (sketch.cursor != next_cursor
                || sketch.snap != next_snap
                || sketch.pending_snap_target != next_target)
        {
            sketch.cursor = next_cursor;
            sketch.snap = next_snap;
            sketch.pending_snap_target = next_target;
            return true;
        }
        false
    }

    pub(super) fn hover_sketch(
        &mut self,
        position: Point<Pixels>,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some((x, y)) = self.viewport_point(position, cx)
            && self.sketch_hover_at(x, y, shift)
        {
            cx.notify();
        }
    }

    /// Whether a click at this screen position lands on the outline's first point.
    pub(super) fn click_closes_sketch(&self, x: f32, y: f32, _cx: &App) -> bool {
        let Some(sketch) = self.sketch.as_ref() else {
            return false;
        };
        if sketch.tool != SketchTool::Line
            || sketch.arc_armed
            || sketch.contour_closed
            || sketch.construction_mode
            || sketch.points.len() < 3
        {
            return false;
        }
        let Some((fx, fy)) = self.sketch_first_screen() else {
            return false;
        };
        (fx - x).hypot(fy - y) <= 12.0
    }

    /// Add the point under the pointer to the outline being drawn (or advance active tool).
    pub(super) fn sketch_add(&mut self, x: f32, y: f32, shift: bool, cx: &mut App) {
        let Some((point, snap, inferred_target)) =
            self.resolve_sketch_plane_detailed(x, y, shift, true, None)
        else {
            return;
        };
        let (tool, construction) = self
            .sketch
            .as_ref()
            .map(|s| (s.tool, s.construction_mode))
            .unwrap_or((SketchTool::Line, false));

        if construction {
            self.sketch_add_construction(tool, point);
            return;
        }

        match tool {
            SketchTool::Line => {
                if let Some(sketch) = self.sketch.as_mut() {
                    let placed_while_snapped = sketch.snap.is_some()
                        && sketch.cursor.is_some_and(|c| c.distance(point) <= 0.25);
                    if sketch.arc_armed && !sketch.points.is_empty() {
                        sketch.push_undo_snapshot();
                        let after = sketch.points.len() - 1;
                        sketch.arcs.retain(|(index, _)| *index != after);
                        sketch.arcs.push((after, point));
                        sketch.arc_armed = false;
                    } else if snap == Some(SketchSnapKind::CloseLoop)
                        && !sketch.contour_closed
                        && sketch.points.len() >= 3
                    {
                        sketch.push_undo_snapshot();
                        sketch.contour_closed = true;
                        let closing_seg = sketch.points.len() - 1;
                        if placed_while_snapped && sketch.auto_constrain {
                            let p_last = sketch.points[closing_seg];
                            let p_first = sketch.points[0];
                            if (p_last.x - p_first.x).abs() <= 1e-6
                                && (p_last.y - p_first.y).abs() > 0.05
                            {
                                sketch.try_push_auto_constraint(ConstraintKind::Vertical {
                                    segment: closing_seg,
                                });
                            } else if (p_last.y - p_first.y).abs() <= 1e-6
                                && (p_last.x - p_first.x).abs() > 0.05
                            {
                                sketch.try_push_auto_constraint(ConstraintKind::Horizontal {
                                    segment: closing_seg,
                                });
                            }
                        }
                    } else if !sketch.contour_closed {
                        sketch.push_undo_snapshot();
                        let prev_idx = sketch.points.len().checked_sub(1);
                        sketch.points.push(point);
                        let new_idx = sketch.points.len() - 1;
                        if placed_while_snapped {
                            sketch.apply_inferred_snap_constraints(
                                prev_idx,
                                new_idx,
                                inferred_target,
                            );
                        }
                    }
                    sketch.cursor = Some(point);
                    sketch.snap = None;
                    sketch.pending_snap_target = None;
                    sketch.re_solve(None);
                }
            }
            SketchTool::Rectangle => {
                let anchor = self
                    .sketch
                    .as_ref()
                    .and_then(|s| s.tool_anchors.first().copied());
                match anchor {
                    None => {
                        if let Some(sketch) = self.sketch.as_mut() {
                            sketch.tool_anchors = vec![point];
                            sketch.cursor = Some(point);
                            sketch.snap = None;
                        }
                    }
                    Some(a) => {
                        let _ = self.commit_rectangle_pair(a, point, cx);
                    }
                }
            }
            SketchTool::Circle => {
                let anchor = self
                    .sketch
                    .as_ref()
                    .and_then(|s| s.tool_anchors.first().copied());
                match anchor {
                    None => {
                        if let Some(sketch) = self.sketch.as_mut() {
                            sketch.tool_anchors = vec![point];
                            sketch.cursor = Some(point);
                            sketch.snap = None;
                        }
                    }
                    Some(center) => {
                        let _ = self.commit_circle_radius(center, center.distance(point), cx);
                    }
                }
            }
            SketchTool::CenterRect => {
                let anchor = self
                    .sketch
                    .as_ref()
                    .and_then(|s| s.tool_anchors.first().copied());
                match anchor {
                    None => {
                        if let Some(sketch) = self.sketch.as_mut() {
                            sketch.tool_anchors = vec![point];
                            sketch.cursor = Some(point);
                            sketch.snap = None;
                        }
                    }
                    Some(center) => {
                        let hx = (point.x - center.x).abs();
                        let hy = (point.y - center.y).abs();
                        let _ = self.apply_center_rect(center, hx, hy);
                    }
                }
            }
            SketchTool::Trim => {
                if let Some((seg, is_construction)) = self.nearest_straight_segment(point) {
                    let _ = self.call(
                        "sketch.trim",
                        json!({
                            "segment": seg,
                            "construction": is_construction,
                            "pick": [point.x, point.y],
                        }),
                        cx,
                    );
                }
            }
            SketchTool::Mirror => {
                if let Some((seg, is_construction)) = self.nearest_straight_segment(point) {
                    let params = if is_construction {
                        json!({ "axis_construction": seg })
                    } else {
                        json!({ "axis_segment": seg })
                    };
                    let _ = self.call("sketch.mirror", params, cx);
                }
            }
            SketchTool::Slot => {
                let anchors = self
                    .sketch
                    .as_ref()
                    .map(|s| s.tool_anchors.clone())
                    .unwrap_or_default();
                match anchors.as_slice() {
                    [] => {
                        if let Some(sketch) = self.sketch.as_mut() {
                            sketch.tool_anchors.push(point);
                            sketch.cursor = Some(point);
                            sketch.snap = None;
                        }
                    }
                    [a] => {
                        if a.distance(point) < 0.05 {
                            let why = "slot centerline length must be at least 0.05".to_owned();
                            self.last_outcome = Some(Outcome::Refused(why));
                            return;
                        }
                        if let Some(sketch) = self.sketch.as_mut() {
                            sketch.tool_anchors.push(point);
                            sketch.cursor = Some(point);
                            sketch.snap = None;
                        }
                    }
                    [a, b, ..] => {
                        let Some(r) = slot_radius_from_point(*a, *b, point) else {
                            let why = "slot centerline length must be at least 0.05".to_owned();
                            self.last_outcome = Some(Outcome::Refused(why));
                            return;
                        };
                        let _ = self.apply_slot(*a, *b, r);
                    }
                }
            }
        }
    }

    fn sketch_add_construction(&mut self, tool: SketchTool, point: cadio_model::Point2) {
        let anchors = self
            .sketch
            .as_ref()
            .map(|s| s.tool_anchors.clone())
            .unwrap_or_default();
        match tool {
            SketchTool::Line => {
                if let Some(sketch) = self.sketch.as_mut() {
                    if let Some(prev) = anchors.last().copied()
                        && prev.distance(point) >= 1e-4
                    {
                        sketch.construction_lines.push(ConstructionSegment {
                            from: prev,
                            to: point,
                        });
                    }
                    sketch.tool_anchors = vec![point];
                    sketch.cursor = Some(point);
                    sketch.snap = None;
                }
            }
            SketchTool::Rectangle => match anchors.as_slice() {
                [] => {
                    if let Some(sketch) = self.sketch.as_mut() {
                        sketch.tool_anchors = vec![point];
                        sketch.cursor = Some(point);
                    }
                }
                [a, ..] => {
                    if let Ok(corners) = rectangle_points(*a, point)
                        && let Some(sketch) = self.sketch.as_mut()
                    {
                        append_construction_loop(sketch, &corners, &[]);
                        sketch.tool_anchors.clear();
                        sketch.cursor = Some(point);
                    }
                }
            },
            SketchTool::CenterRect => match anchors.as_slice() {
                [] => {
                    if let Some(sketch) = self.sketch.as_mut() {
                        sketch.tool_anchors = vec![point];
                        sketch.cursor = Some(point);
                    }
                }
                [c, ..] => {
                    let _ =
                        self.apply_center_rect(*c, (point.x - c.x).abs(), (point.y - c.y).abs());
                }
            },
            SketchTool::Circle => match anchors.as_slice() {
                [] => {
                    if let Some(sketch) = self.sketch.as_mut() {
                        sketch.tool_anchors = vec![point];
                        sketch.cursor = Some(point);
                    }
                }
                [center, ..] => {
                    let r = center.distance(point);
                    if let Ok((pts, arcs)) = circle_profile(*center, r)
                        && let Some(sketch) = self.sketch.as_mut()
                    {
                        append_construction_loop(sketch, &pts, &arcs);
                        sketch.tool_anchors.clear();
                        sketch.cursor = Some(point);
                    }
                }
            },
            SketchTool::Trim | SketchTool::Mirror => {}
            SketchTool::Slot => match anchors.as_slice() {
                [] => {
                    if let Some(sketch) = self.sketch.as_mut() {
                        sketch.tool_anchors = vec![point];
                        sketch.cursor = Some(point);
                    }
                }
                [a] => {
                    if a.distance(point) >= 0.05
                        && let Some(sketch) = self.sketch.as_mut()
                    {
                        sketch.tool_anchors.push(point);
                        sketch.cursor = Some(point);
                    }
                }
                [a, b, ..] => {
                    if let Some(r) = slot_radius_from_point(*a, *b, point) {
                        let _ = self.apply_slot(*a, *b, r);
                    }
                }
            },
        }
    }

    fn commit_rectangle_pair(
        &mut self,
        anchor: cadio_model::Point2,
        corner_b: cadio_model::Point2,
        cx: &mut App,
    ) -> Result<super::CallOutcome, super::CommandError> {
        let corners = match rectangle_points(anchor, corner_b) {
            Ok(corners) => corners,
            Err(why) => {
                self.last_outcome = Some(Outcome::Refused(why.clone()));
                return Err(super::CommandError::Refused(why));
            }
        };
        if let Some(sketch) = self.sketch.as_mut() {
            if sketch.construction_mode {
                append_construction_loop(sketch, &corners, &[]);
                sketch.tool_anchors.clear();
                sketch.typed.clear();
                return Ok(super::CallOutcome {
                    result: json!({ "construction": sketch.construction_lines.len() }),
                    warnings: Vec::new(),
                });
            }
            sketch.points = corners;
            sketch.arcs.clear();
            sketch.contour_closed = true;
            sketch.tool_anchors.clear();
            sketch.arc_armed = false;
            sketch.typed.clear();
        }
        self.sketch_close(cx)
    }

    fn commit_circle_radius(
        &mut self,
        center: cadio_model::Point2,
        radius: f64,
        cx: &mut App,
    ) -> Result<super::CallOutcome, super::CommandError> {
        let (points, arcs) = match circle_profile(center, radius) {
            Ok(built) => built,
            Err(why) => {
                self.last_outcome = Some(Outcome::Refused(why.clone()));
                return Err(super::CommandError::Refused(why));
            }
        };
        if let Some(sketch) = self.sketch.as_mut() {
            if sketch.construction_mode {
                append_construction_loop(sketch, &points, &arcs);
                sketch.tool_anchors.clear();
                sketch.typed.clear();
                return Ok(super::CallOutcome {
                    result: json!({ "construction": sketch.construction_lines.len() }),
                    warnings: Vec::new(),
                });
            }
            sketch.points = points;
            sketch.arcs = arcs;
            sketch.contour_closed = true;
            sketch.tool_anchors.clear();
            sketch.arc_armed = false;
            sketch.typed.clear();
        }
        self.sketch_close(cx)
    }

    fn apply_center_rect(
        &mut self,
        center: cadio_model::Point2,
        half_w: f64,
        half_h: f64,
    ) -> Result<(), super::CommandError> {
        let corners = match sketch_constraints::center_rect_points(center, half_w, half_h) {
            Ok(corners) => corners,
            Err(why) => {
                self.last_outcome = Some(Outcome::Refused(why.clone()));
                return Err(super::CommandError::Refused(why));
            }
        };
        if let Some(sketch) = self.sketch.as_mut() {
            if sketch.construction_mode {
                append_construction_loop(sketch, &corners, &[]);
                sketch.tool_anchors.clear();
                sketch.typed.clear();
                sketch.snap = None;
            } else {
                sketch.push_undo_snapshot();
                sketch.points = corners;
                sketch.arcs.clear();
                sketch.constraints.clear();
                sketch.selected_segments.clear();
                sketch.contour_closed = true;
                sketch.tool = SketchTool::Line;
                sketch.tool_anchors.clear();
                sketch.arc_armed = false;
                sketch.typed.clear();
                sketch.snap = None;
                sketch.re_solve(None);
            }
        }
        Ok(())
    }

    fn apply_slot(
        &mut self,
        a: cadio_model::Point2,
        b: cadio_model::Point2,
        radius: f64,
    ) -> Result<(), super::CommandError> {
        let (pts, arcs) = match sketch_constraints::slot_profile(a, b, radius) {
            Ok(built) => built,
            Err(why) => {
                self.last_outcome = Some(Outcome::Refused(why.clone()));
                return Err(super::CommandError::Refused(why));
            }
        };
        if let Some(sketch) = self.sketch.as_mut() {
            if sketch.construction_mode {
                append_construction_loop(sketch, &pts, &arcs);
                sketch.tool_anchors.clear();
                sketch.typed.clear();
                sketch.snap = None;
            } else {
                sketch.push_undo_snapshot();
                sketch.points = pts;
                sketch.arcs = arcs;
                sketch.constraints.clear();
                sketch.selected_segments.clear();
                sketch.contour_closed = true;
                sketch.tool = SketchTool::Line;
                sketch.tool_anchors.clear();
                sketch.arc_armed = false;
                sketch.typed.clear();
                sketch.snap = None;
                sketch.re_solve(None);
            }
        }
        Ok(())
    }

    pub(super) fn apply_sketch_input(
        &mut self,
        raw: &str,
        commit: bool,
        cx: &mut App,
    ) -> Result<Option<super::CallOutcome>, super::CommandError> {
        let trimmed = raw.trim().to_owned();
        if !commit {
            if let Some(sketch) = self.sketch.as_mut() {
                if !trimmed.starts_with('=') {
                    let _ =
                        parse_sketch_input(&trimmed).map_err(super::CommandError::InvalidParams)?;
                }
                sketch.typed = trimmed;
                sketch.typed_replace = false;
            }
            return Ok(None);
        }

        let (parsed, formula_expr): (SketchInputValue, Option<String>) = if let Some(raw_expr) =
            trimmed.strip_prefix('=')
        {
            let expr = raw_expr.trim();
            if expr.is_empty() {
                let why = "sketch formula after `=` cannot be empty".to_owned();
                self.last_outcome = Some(Outcome::Refused(why.clone()));
                return Err(super::CommandError::Refused(why));
            }
            let val = cadio_model::evaluate_expression(expr, self.session.evaluated_parameters())
                .map_err(|err| {
                let why = err.to_string();
                self.last_outcome = Some(Outcome::Refused(why.clone()));
                super::CommandError::Refused(why)
            })?;
            if !val.is_finite() || val <= 0.0 {
                let why = format!(
                    "sketch formula `={expr}` must evaluate to a finite positive number, got {val}"
                );
                self.last_outcome = Some(Outcome::Refused(why.clone()));
                return Err(super::CommandError::Refused(why));
            }
            (SketchInputValue::Single(val), Some(expr.to_owned()))
        } else {
            let val = parse_sketch_input(&trimmed).map_err(super::CommandError::InvalidParams)?;
            (val, None)
        };

        let editing_c_idx = self.sketch.as_ref().and_then(|s| s.editing_constraint);
        if let Some(idx) = editing_c_idx {
            let SketchInputValue::Single(value) = parsed else {
                let why = "distance constraint requires a single positive number".to_owned();
                self.last_outcome = Some(Outcome::Refused(why.clone()));
                return Err(super::CommandError::Refused(why));
            };
            if !value.is_finite() || value <= 0.0 {
                let why = "distance constraint must be > 0.0".to_owned();
                self.last_outcome = Some(Outcome::Refused(why.clone()));
                return Err(super::CommandError::Refused(why));
            }
            if let Some(sketch) = self.sketch.as_mut() {
                let updated = sketch.constraints.get(idx).and_then(|c| match c.kind {
                    ConstraintKind::Distance { a, b, .. } => {
                        Some(ConstraintKind::Distance { a, b, value })
                    }
                    ConstraintKind::Radius { arc, .. } => {
                        Some(ConstraintKind::Radius { arc, value })
                    }
                    _ => None,
                });
                if let Some(next_kind) = updated
                    && sketch_constraints::validate_constraint(
                        next_kind,
                        &sketch.points,
                        &sketch.arcs,
                        &sketch.projected_circles,
                    )
                    .is_ok()
                {
                    sketch.push_undo_snapshot();
                    sketch.constraints[idx].kind = next_kind;
                    if let Some(expr) = &formula_expr {
                        sketch.pending_constraint_bindings.insert(idx, expr.clone());
                    } else {
                        sketch.pending_constraint_bindings.remove(&idx);
                    }
                    sketch.re_solve(None);
                }
                sketch.editing_constraint = None;
                sketch.typed.clear();
                sketch.typed_replace = false;
            }
            return Ok(None);
        }

        let has_x = raw.contains('x') || raw.contains('X');
        let (tool, construction, anchors, line_anchor, cursor, contour_closed, selected_seg) = {
            let Some(sketch) = self.sketch.as_ref() else {
                return Err(super::CommandError::Refused("no active sketch".to_owned()));
            };
            let line_anchor = if sketch.construction_mode {
                sketch.tool_anchors.last().copied()
            } else {
                sketch.points.last().copied()
            };
            (
                sketch.tool,
                sketch.construction_mode,
                sketch.tool_anchors.clone(),
                line_anchor,
                sketch.cursor,
                sketch.contour_closed,
                sketch.selected_segments.last().copied(),
            )
        };

        let dir_from_cursor = |prev: cadio_model::Point2| -> (f64, f64) {
            cursor
                .and_then(|c| {
                    let dx = c.x - prev.x;
                    let dy = c.y - prev.y;
                    let mag = dx.hypot(dy);
                    (mag > 1e-6).then_some((dx / mag, dy / mag))
                })
                .unwrap_or((1.0, 0.0))
        };

        match tool {
            SketchTool::Trim | SketchTool::Mirror => Ok(None),
            SketchTool::Line => match parsed {
                SketchInputValue::Pair(u, v) => {
                    let pt = cadio_model::Point2::new(u, v);
                    if let Some(sketch) = self.sketch.as_mut() {
                        if construction {
                            if let Some(prev) = sketch.tool_anchors.last().copied()
                                && prev.distance(pt) >= 1e-4
                            {
                                sketch
                                    .construction_lines
                                    .push(ConstructionSegment { from: prev, to: pt });
                            }
                            sketch.tool_anchors = vec![pt];
                        } else if sketch.arc_armed && !sketch.points.is_empty() {
                            sketch.push_undo_snapshot();
                            let after = sketch.points.len() - 1;
                            sketch.arcs.retain(|(index, _)| *index != after);
                            sketch.arcs.push((after, pt));
                            sketch.arc_armed = false;
                        } else if !sketch.contour_closed {
                            sketch.push_undo_snapshot();
                            sketch.points.push(pt);
                        }
                        sketch.cursor = Some(pt);
                        sketch.snap = None;
                        sketch.pending_snap_target = None;
                        sketch.typed.clear();
                        sketch.re_solve(None);
                    }
                    Ok(None)
                }
                SketchInputValue::Single(len) => {
                    if let Some(expr) = &formula_expr
                        && !construction
                        && contour_closed
                        && let Some(seg) = selected_seg
                        && let Some(sketch) = self.sketch.as_mut()
                    {
                        let next_kind = if sketch.arcs.iter().any(|(after, _)| *after == seg) {
                            ConstraintKind::Radius {
                                arc: seg,
                                value: len,
                            }
                        } else if let Some((a, b)) = sketch.segment_endpoints(seg) {
                            ConstraintKind::Distance { a, b, value: len }
                        } else {
                            return Err(super::CommandError::Refused(format!(
                                "selected segment {seg} is out of bounds"
                            )));
                        };
                        sketch_constraints::validate_constraint(
                            next_kind,
                            &sketch.points,
                            &sketch.arcs,
                            &sketch.projected_circles,
                        )
                        .map_err(super::CommandError::Refused)?;
                        sketch.push_undo_snapshot();
                        let c_idx = if let Some(pos) = sketch
                            .constraints
                            .iter()
                            .position(|c| same_constraint_target(c.kind, next_kind))
                        {
                            sketch.constraints[pos].kind = next_kind;
                            pos
                        } else {
                            sketch.constraints.push(SketchConstraint::new(next_kind));
                            sketch.constraints.len() - 1
                        };
                        sketch
                            .pending_constraint_bindings
                            .insert(c_idx, expr.clone());
                        sketch.re_solve(None);
                        sketch.typed.clear();
                        sketch.typed_replace = false;
                        return Ok(None);
                    }
                    if !len.is_finite() || len < 0.05 {
                        let why = "segment length must be at least 0.05".to_owned();
                        self.last_outcome = Some(Outcome::Refused(why.clone()));
                        return Err(super::CommandError::Refused(why));
                    }
                    let Some(prev) = line_anchor else {
                        let why =
                            "place a starting point before entering segment length".to_owned();
                        self.last_outcome = Some(Outcome::Refused(why.clone()));
                        return Err(super::CommandError::Refused(why));
                    };
                    let dir = dir_from_cursor(prev);
                    let next = cadio_model::Point2::new(prev.x + dir.0 * len, prev.y + dir.1 * len);
                    if let Some(sketch) = self.sketch.as_mut() {
                        if construction {
                            sketch.construction_lines.push(ConstructionSegment {
                                from: prev,
                                to: next,
                            });
                            sketch.tool_anchors = vec![next];
                        } else if !sketch.contour_closed {
                            sketch.push_undo_snapshot();
                            let prev_idx = sketch.points.len().checked_sub(1);
                            let pending_target = sketch.pending_snap_target;
                            sketch.points.push(next);
                            let new_idx = sketch.points.len() - 1;
                            sketch.apply_inferred_snap_constraints(
                                prev_idx,
                                new_idx,
                                pending_target,
                            );
                            if let (Some(expr), Some(a)) = (&formula_expr, prev_idx) {
                                let kind = ConstraintKind::Distance {
                                    a,
                                    b: new_idx,
                                    value: len,
                                };
                                sketch.constraints.push(SketchConstraint::new(kind));
                                let c_idx = sketch.constraints.len() - 1;
                                sketch
                                    .pending_constraint_bindings
                                    .insert(c_idx, expr.clone());
                            }
                        }
                        sketch.cursor = Some(next);
                        sketch.snap = None;
                        sketch.pending_snap_target = None;
                        sketch.typed.clear();
                        sketch.re_solve(None);
                    }
                    Ok(None)
                }
            },
            SketchTool::Rectangle => {
                if let Some(p0) = anchors.first().copied() {
                    let (dx, dy) = match parsed {
                        SketchInputValue::Single(s) => (s, s),
                        SketchInputValue::Pair(w, h) => (w, h),
                    };
                    let sx = if cursor.is_some_and(|c| c.x < p0.x - 1e-6) {
                        -1.0
                    } else {
                        1.0
                    };
                    let sy = if cursor.is_some_and(|c| c.y < p0.y - 1e-6) {
                        -1.0
                    } else {
                        1.0
                    };
                    let off_x = if dx < 0.0 { dx } else { sx * dx };
                    let off_y = if dy < 0.0 { dy } else { sy * dy };
                    let corner_b = cadio_model::Point2::new(p0.x + off_x, p0.y + off_y);
                    if let Some(expr) = &formula_expr
                        && !construction
                    {
                        let corners =
                            rectangle_points(p0, corner_b).map_err(super::CommandError::Refused)?;
                        if let Some(sketch) = self.sketch.as_mut() {
                            sketch.points = corners;
                            sketch.arcs.clear();
                            sketch.contour_closed = true;
                            sketch.tool_anchors.clear();
                            sketch.arc_armed = false;
                            sketch.typed.clear();
                            sketch.constraints = vec![
                                SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
                                SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
                                SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
                                SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
                                SketchConstraint::new(ConstraintKind::Distance {
                                    a: 0,
                                    b: 1,
                                    value: dx.abs(),
                                }),
                                SketchConstraint::new(ConstraintKind::Distance {
                                    a: 1,
                                    b: 2,
                                    value: dy.abs(),
                                }),
                            ];
                            sketch.pending_constraint_bindings.insert(4, expr.clone());
                            sketch.pending_constraint_bindings.insert(5, expr.clone());
                            sketch.re_solve(None);
                        }
                        return self.sketch_close(cx).map(Some);
                    }
                    self.commit_rectangle_pair(p0, corner_b, cx)
                        .map(|res| if construction { None } else { Some(res) })
                } else {
                    match parsed {
                        SketchInputValue::Pair(u, v) => {
                            let pt = cadio_model::Point2::new(u, v);
                            if let Some(sketch) = self.sketch.as_mut() {
                                sketch.tool_anchors = vec![pt];
                                sketch.cursor = Some(pt);
                                sketch.snap = None;
                                sketch.typed.clear();
                            }
                            Ok(None)
                        }
                        SketchInputValue::Single(_) => {
                            let why = "enter corner coordinates `x, y` first (or click a corner)"
                                .to_owned();
                            self.last_outcome = Some(Outcome::Refused(why.clone()));
                            Err(super::CommandError::Refused(why))
                        }
                    }
                }
            }
            SketchTool::CenterRect => {
                if let Some(center) = anchors.first().copied() {
                    let (w, h) = match parsed {
                        SketchInputValue::Single(s) => (s, s),
                        SketchInputValue::Pair(w, h) => (w, h),
                    };
                    if w <= 0.0 || h <= 0.0 {
                        let why =
                            "center rectangle needs positive width and height of at least 0.1"
                                .to_owned();
                        self.last_outcome = Some(Outcome::Refused(why.clone()));
                        return Err(super::CommandError::Refused(why));
                    }
                    self.apply_center_rect(center, w * 0.5, h * 0.5)?;
                    if let Some(expr) = &formula_expr
                        && !construction
                        && let Some(sketch) = self.sketch.as_mut()
                    {
                        sketch.constraints = vec![
                            SketchConstraint::new(ConstraintKind::Horizontal { segment: 0 }),
                            SketchConstraint::new(ConstraintKind::Vertical { segment: 1 }),
                            SketchConstraint::new(ConstraintKind::Horizontal { segment: 2 }),
                            SketchConstraint::new(ConstraintKind::Vertical { segment: 3 }),
                            SketchConstraint::new(ConstraintKind::Distance {
                                a: 0,
                                b: 1,
                                value: w,
                            }),
                            SketchConstraint::new(ConstraintKind::Distance {
                                a: 1,
                                b: 2,
                                value: h,
                            }),
                        ];
                        sketch.pending_constraint_bindings.insert(4, expr.clone());
                        sketch.pending_constraint_bindings.insert(5, expr.clone());
                        sketch.re_solve(None);
                    }
                    Ok(None)
                } else {
                    match parsed {
                        SketchInputValue::Pair(u, v) => {
                            let pt = cadio_model::Point2::new(u, v);
                            if let Some(sketch) = self.sketch.as_mut() {
                                sketch.tool_anchors = vec![pt];
                                sketch.cursor = Some(pt);
                                sketch.snap = None;
                                sketch.typed.clear();
                            }
                            Ok(None)
                        }
                        SketchInputValue::Single(_) => {
                            let why = "enter center coordinates `x, y` first (or click center)"
                                .to_owned();
                            self.last_outcome = Some(Outcome::Refused(why.clone()));
                            Err(super::CommandError::Refused(why))
                        }
                    }
                }
            }
            SketchTool::Circle => {
                if let Some(center) = anchors.first().copied() {
                    let radius = match parsed {
                        SketchInputValue::Single(r) => r,
                        SketchInputValue::Pair(dx, dy) => {
                            cadio_model::Point2::new(dx, dy).distance(center)
                        }
                    };
                    if let Some(expr) = &formula_expr
                        && !construction
                    {
                        let (points, arcs) =
                            circle_profile(center, radius).map_err(super::CommandError::Refused)?;
                        if let Some(sketch) = self.sketch.as_mut() {
                            sketch.points = points;
                            sketch.arcs = arcs;
                            sketch.contour_closed = true;
                            sketch.tool_anchors.clear();
                            sketch.arc_armed = false;
                            sketch.typed.clear();
                            sketch.constraints = vec![
                                SketchConstraint::new(ConstraintKind::Radius {
                                    arc: 0,
                                    value: radius,
                                }),
                                SketchConstraint::new(ConstraintKind::Radius {
                                    arc: 1,
                                    value: radius,
                                }),
                                SketchConstraint::new(ConstraintKind::Distance {
                                    a: 0,
                                    b: 1,
                                    value: 2.0 * radius,
                                }),
                            ];
                            sketch.pending_constraint_bindings.insert(0, expr.clone());
                            sketch.pending_constraint_bindings.insert(1, expr.clone());
                            sketch
                                .pending_constraint_bindings
                                .insert(2, format!("({expr}) * 2"));
                            sketch.re_solve(None);
                        }
                        return self.sketch_close(cx).map(Some);
                    }
                    self.commit_circle_radius(center, radius, cx)
                        .map(|res| if construction { None } else { Some(res) })
                } else {
                    match parsed {
                        SketchInputValue::Pair(u, v) => {
                            let pt = cadio_model::Point2::new(u, v);
                            if let Some(sketch) = self.sketch.as_mut() {
                                sketch.tool_anchors = vec![pt];
                                sketch.cursor = Some(pt);
                                sketch.snap = None;
                                sketch.typed.clear();
                            }
                            Ok(None)
                        }
                        SketchInputValue::Single(_) => {
                            let why =
                                "enter circle center coordinates `x, y` first (or click center)"
                                    .to_owned();
                            self.last_outcome = Some(Outcome::Refused(why.clone()));
                            Err(super::CommandError::Refused(why))
                        }
                    }
                }
            }
            SketchTool::Slot => match anchors.as_slice() {
                [] => match parsed {
                    SketchInputValue::Pair(u, v) => {
                        let pt = cadio_model::Point2::new(u, v);
                        if let Some(sketch) = self.sketch.as_mut() {
                            sketch.tool_anchors = vec![pt];
                            sketch.cursor = Some(pt);
                            sketch.snap = None;
                            sketch.typed.clear();
                        }
                        Ok(None)
                    }
                    SketchInputValue::Single(_) => {
                        let why =
                            "enter slot start coordinates `x, y` first (or click start)".to_owned();
                        self.last_outcome = Some(Outcome::Refused(why.clone()));
                        Err(super::CommandError::Refused(why))
                    }
                },
                [a] => match parsed {
                    SketchInputValue::Pair(l, w) if has_x => {
                        if !l.is_finite() || l < 0.05 || !w.is_finite() || w < 0.1 {
                            let why = "slot needs length >= 0.05 and width >= 0.1".to_owned();
                            self.last_outcome = Some(Outcome::Refused(why.clone()));
                            return Err(super::CommandError::Refused(why));
                        }
                        let dir = dir_from_cursor(*a);
                        let b = cadio_model::Point2::new(a.x + dir.0 * l, a.y + dir.1 * l);
                        self.apply_slot(*a, b, w * 0.5)?;
                        Ok(None)
                    }
                    SketchInputValue::Pair(u, v) => {
                        let b = cadio_model::Point2::new(u, v);
                        if a.distance(b) < 0.05 {
                            let why = "slot centerline length must be at least 0.05".to_owned();
                            self.last_outcome = Some(Outcome::Refused(why.clone()));
                            return Err(super::CommandError::Refused(why));
                        }
                        if let Some(sketch) = self.sketch.as_mut() {
                            sketch.tool_anchors.push(b);
                            sketch.cursor = Some(b);
                            sketch.snap = None;
                            sketch.typed.clear();
                        }
                        Ok(None)
                    }
                    SketchInputValue::Single(len) => {
                        if !len.is_finite() || len < 0.05 {
                            let why = "slot centerline length must be at least 0.05".to_owned();
                            self.last_outcome = Some(Outcome::Refused(why.clone()));
                            return Err(super::CommandError::Refused(why));
                        }
                        let dir = dir_from_cursor(*a);
                        let b = cadio_model::Point2::new(a.x + dir.0 * len, a.y + dir.1 * len);
                        if let Some(sketch) = self.sketch.as_mut() {
                            sketch.tool_anchors.push(b);
                            sketch.cursor = Some(b);
                            sketch.snap = None;
                            sketch.typed.clear();
                        }
                        Ok(None)
                    }
                },
                [a, b, ..] => {
                    let radius = match parsed {
                        SketchInputValue::Single(width) => {
                            if width <= 0.0 {
                                let why = "slot width must be positive".to_owned();
                                self.last_outcome = Some(Outcome::Refused(why.clone()));
                                return Err(super::CommandError::Refused(why));
                            }
                            width * 0.5
                        }
                        SketchInputValue::Pair(u, v) => {
                            slot_radius_from_point(*a, *b, cadio_model::Point2::new(u, v))
                                .unwrap_or(0.0)
                        }
                    };
                    self.apply_slot(*a, *b, radius)?;
                    if let Some(expr) = &formula_expr
                        && !construction
                        && let Some(sketch) = self.sketch.as_mut()
                    {
                        sketch
                            .constraints
                            .push(SketchConstraint::new(ConstraintKind::Radius {
                                arc: 1,
                                value: radius,
                            }));
                        let c_idx = sketch.constraints.len() - 1;
                        sketch
                            .pending_constraint_bindings
                            .insert(c_idx, format!("({expr}) * 0.5"));
                        sketch.re_solve(None);
                    }
                    Ok(None)
                }
            },
        }
    }

    pub(super) fn move_sketch_vertex(
        &mut self,
        index: usize,
        x: f64,
        y: f64,
    ) -> Result<cadio_model::Point2, String> {
        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
        if index >= sketch.points.len() {
            return Err(format!(
                "vertex index {index} is out of bounds for {} vertices",
                sketch.points.len()
            ));
        }
        if !x.is_finite() || !y.is_finite() {
            return Err("vertex coordinates must be finite".to_owned());
        }
        sketch.push_undo_snapshot();
        sketch.points[index] = cadio_model::Point2::new(clean_sketch_zero(x), clean_sketch_zero(y));
        sketch.re_solve(Some(index));
        Ok(sketch.points[index])
    }

    pub(super) fn toggle_sketch_construction(
        &mut self,
        explicit: Option<bool>,
    ) -> Result<bool, String> {
        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
        let next = explicit.unwrap_or(!sketch.construction_mode);
        sketch.construction_mode = next;
        sketch.tool_anchors.clear();
        sketch.arc_armed = false;
        sketch.snap = None;
        Ok(next)
    }

    pub(super) fn offset_sketch_loop(&mut self, distance: f64) -> Result<(), String> {
        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
        let (next_pts, next_arcs) =
            sketch_constraints::offset_profile_loop(&sketch.points, &sketch.arcs, distance)?;
        sketch.push_undo_snapshot();
        sketch.points = next_pts;
        sketch.arcs = next_arcs;
        sketch.contour_closed = true;
        sketch.tool = SketchTool::Line;
        sketch.tool_anchors.clear();
        sketch.arc_armed = false;
        for constraint in &mut sketch.constraints {
            match &mut constraint.kind {
                ConstraintKind::Distance { a, b, value }
                    if *a < sketch.points.len() && *b < sketch.points.len() =>
                {
                    *value = sketch.points[*a].distance(sketch.points[*b]);
                }
                ConstraintKind::Fixed { vertex, x, y } if *vertex < sketch.points.len() => {
                    *x = clean_sketch_zero(sketch.points[*vertex].x);
                    *y = clean_sketch_zero(sketch.points[*vertex].y);
                }
                ConstraintKind::Radius { arc, value } if *arc < sketch.points.len() => {
                    let from = sketch.points[*arc];
                    let to = sketch.points[(*arc + 1) % sketch.points.len()];
                    if let Some((_, through)) = sketch.arcs.iter().find(|(a, _)| *a == *arc)
                        && let Ok(cadio_model::Segment::Arc { radius, .. }) =
                            cadio_model::Segment::arc_through(from, *through, to)
                    {
                        *value = radius;
                    }
                }
                _ => {}
            }
        }
        sketch.re_solve(None);
        Ok(())
    }

    pub(super) fn project_scene_edges(
        &mut self,
        entity_filter: Option<&str>,
    ) -> Result<usize, String> {
        let (plane, edit_id) = {
            let Some(sketch) = self.sketch.as_ref() else {
                return Err("no active sketch".to_owned());
            };
            (
                sketch.plane,
                sketch.edit_target.as_ref().map(|t| t.id.clone()),
            )
        };
        let scene = self.session.scene();
        let mut new_refs: Vec<ProjectedEdgeRef> = Vec::new();
        let mut new_circles: Vec<cadio_model::Point2> = Vec::new();

        for entity in &scene {
            let id = entity.id.to_string();
            if !entity.visible || id == crate::session::PENDING_ID {
                continue;
            }
            if let Some(target) = entity_filter {
                if id != target {
                    continue;
                }
            } else if edit_id.as_deref() == Some(id.as_str()) {
                continue;
            }
            for curve in &entity.edges {
                let sampled = curve.sampled_between();
                let mut pts2d: Vec<cadio_model::Point2> = sampled
                    .into_iter()
                    .map(|p| {
                        let p2 = plane.to_2d(cadio_model::Point3::new(
                            f64::from(p.x),
                            f64::from(p.y),
                            f64::from(p.z),
                        ));
                        cadio_model::Point2::new(clean_sketch_zero(p2.x), clean_sketch_zero(p2.y))
                    })
                    .collect();
                pts2d.dedup_by(|a, b| a.distance(*b) <= 1e-6);
                let arc_center = if let SceneCurve::Arc {
                    centre,
                    normal,
                    radius,
                    ..
                } = *curve
                {
                    let py = plane.y_axis();
                    match project_3d_circle_to_sketch(
                        [plane.origin.x, plane.origin.y, plane.origin.z],
                        [plane.x_axis.x, plane.x_axis.y, plane.x_axis.z],
                        [py.x, py.y, py.z],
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
                    ) {
                        Some(ProjectedReference::ProjectedCircle { center, radius }) => {
                            Some((center, radius))
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some((center, _)) = arc_center
                    && !new_circles.iter().any(|c| c.distance(center) <= 1e-4)
                {
                    new_circles.push(center);
                }
                let span_ok = pts2d.len() >= 2
                    && pts2d.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() >= 1e-4;
                if !span_ok {
                    continue;
                }
                if !new_refs
                    .iter()
                    .any(|existing| projected_segments_match(&existing.points, &pts2d))
                {
                    new_refs.push(ProjectedEdgeRef {
                        points: pts2d,
                        arc_center,
                    });
                }
            }
        }

        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
        for edge in new_refs {
            if !sketch
                .projected_edges
                .iter()
                .any(|existing| projected_segments_match(&existing.points, &edge.points))
            {
                sketch.projected_edges.push(edge);
            }
        }
        for center in new_circles {
            if !sketch
                .projected_circles
                .iter()
                .any(|existing| existing.distance(center) <= 1e-4)
            {
                sketch.projected_circles.push(center);
            }
        }
        Ok(sketch.projected_edges.len())
    }

    pub(super) fn project_reference_geometry(
        &mut self,
        entity_filter: Option<&str>,
        edge_filter: Option<usize>,
    ) -> Result<Value, String> {
        let (plane, edit_id) = {
            let Some(sketch) = self.sketch.as_ref() else {
                return Err("no active sketch".to_owned());
            };
            (
                sketch.plane,
                sketch.edit_target.as_ref().map(|t| t.id.clone()),
            )
        };
        let origin = [plane.origin.x, plane.origin.y, plane.origin.z];
        let u_axis = [plane.x_axis.x, plane.x_axis.y, plane.x_axis.z];
        let py = plane.y_axis();
        let v_axis = [py.x, py.y, py.z];

        let scene = self.session.scene();
        let mut new_refs: Vec<ProjectedEdgeRef> = Vec::new();
        let mut new_circles: Vec<cadio_model::Point2> = Vec::new();
        let mut references: Vec<ProjectedReference> = Vec::new();

        for entity in &scene {
            let id = entity.id.to_string();
            if !entity.visible || id == crate::session::PENDING_ID {
                continue;
            }
            if let Some(target) = entity_filter {
                if id != target {
                    continue;
                }
            } else if edit_id.as_deref() == Some(id.as_str()) {
                continue;
            }
            for (idx, curve) in entity.edges.iter().enumerate() {
                if edge_filter.is_some_and(|wanted| wanted != idx) {
                    continue;
                }
                match *curve {
                    SceneCurve::Line { from, to } => {
                        let projected = project_3d_line_to_sketch(
                            origin,
                            u_axis,
                            v_axis,
                            [f64::from(from.x), f64::from(from.y), f64::from(from.z)],
                            [f64::from(to.x), f64::from(to.y), f64::from(to.z)],
                        );
                        if let ProjectedReference::ProjectedSegment { a, b } = projected
                            && a.distance(b) >= 1e-4
                        {
                            let pts2d = vec![a, b];
                            if !new_refs
                                .iter()
                                .any(|existing| projected_segments_match(&existing.points, &pts2d))
                            {
                                new_refs.push(ProjectedEdgeRef {
                                    points: pts2d,
                                    arc_center: None,
                                });
                            }
                            references.push(projected);
                        }
                    }
                    SceneCurve::Arc {
                        centre,
                        normal,
                        radius,
                        ..
                    } => {
                        let arc_ref = project_3d_circle_to_sketch(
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
                        );
                        let mut pts2d: Vec<cadio_model::Point2> = curve
                            .sampled_between()
                            .into_iter()
                            .map(|p| {
                                let p2 = plane.to_2d(cadio_model::Point3::new(
                                    f64::from(p.x),
                                    f64::from(p.y),
                                    f64::from(p.z),
                                ));
                                cadio_model::Point2::new(
                                    clean_sketch_zero(p2.x),
                                    clean_sketch_zero(p2.y),
                                )
                            })
                            .collect();
                        pts2d.dedup_by(|a, b| a.distance(*b) <= 1e-6);
                        let arc_center = match arc_ref {
                            Some(ProjectedReference::ProjectedCircle { center, radius }) => {
                                if !new_circles.iter().any(|c| c.distance(center) <= 1e-4) {
                                    new_circles.push(center);
                                }
                                references
                                    .push(ProjectedReference::ProjectedCircle { center, radius });
                                Some((center, radius))
                            }
                            _ => None,
                        };
                        let span_ok = pts2d.len() >= 2
                            && pts2d.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() >= 1e-4;
                        if span_ok
                            && !new_refs
                                .iter()
                                .any(|existing| projected_segments_match(&existing.points, &pts2d))
                        {
                            new_refs.push(ProjectedEdgeRef {
                                points: pts2d,
                                arc_center,
                            });
                        }
                    }
                    SceneCurve::Ellipse { .. } => {
                        let mut pts2d: Vec<cadio_model::Point2> = curve
                            .sampled_between()
                            .into_iter()
                            .map(|p| {
                                let p2 = plane.to_2d(cadio_model::Point3::new(
                                    f64::from(p.x),
                                    f64::from(p.y),
                                    f64::from(p.z),
                                ));
                                cadio_model::Point2::new(
                                    clean_sketch_zero(p2.x),
                                    clean_sketch_zero(p2.y),
                                )
                            })
                            .collect();
                        pts2d.dedup_by(|a, b| a.distance(*b) <= 1e-6);
                        let span_ok = pts2d.len() >= 2
                            && pts2d.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() >= 1e-4;
                        if span_ok
                            && !new_refs
                                .iter()
                                .any(|existing| projected_segments_match(&existing.points, &pts2d))
                        {
                            new_refs.push(ProjectedEdgeRef {
                                points: pts2d,
                                arc_center: None,
                            });
                        }
                    }
                }
            }
        }

        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
        for edge in new_refs {
            if !sketch
                .projected_edges
                .iter()
                .any(|existing| projected_segments_match(&existing.points, &edge.points))
            {
                sketch.projected_edges.push(edge);
            }
        }
        for center in new_circles {
            if !sketch
                .projected_circles
                .iter()
                .any(|existing| existing.distance(center) <= 1e-4)
            {
                sketch.projected_circles.push(center);
            }
        }
        Ok(json!({
            "entity": entity_filter,
            "edge": edge_filter,
            "projected": sketch.projected_edges.len(),
            "circles": sketch.projected_circles.len(),
            "references": references,
        }))
    }

    fn nearest_straight_segment(&self, pt: cadio_model::Point2) -> Option<(usize, bool)> {
        let sketch = self.sketch.as_ref()?;
        let dist_to_seg = |a: cadio_model::Point2, b: cadio_model::Point2| -> f64 {
            let dx = b.x - a.x;
            let dy = b.y - a.y;
            let len_sq = dx * dx + dy * dy;
            if len_sq <= 1e-12 {
                return a.distance(pt);
            }
            let t = (((pt.x - a.x) * dx + (pt.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
            let proj = cadio_model::Point2::new(a.x + dx * t, a.y + dy * t);
            proj.distance(pt)
        };
        let mut best: Option<(f64, usize, bool)> = None;
        let contour_segs = if sketch.contour_closed {
            sketch.segment_count()
        } else {
            sketch.points.len().saturating_sub(1)
        };
        for seg_idx in 0..contour_segs {
            if sketch.arcs.iter().any(|(after, _)| *after == seg_idx) {
                continue;
            }
            if let Some((a_idx, b_idx)) = sketch.segment_endpoints(seg_idx) {
                let d = dist_to_seg(sketch.points[a_idx], sketch.points[b_idx]);
                if best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, seg_idx, false));
                }
            }
        }
        for (c_idx, seg) in sketch.construction_lines.iter().enumerate() {
            let d = dist_to_seg(seg.from, seg.to);
            if best.is_none_or(|(bd, _, _)| d < bd) {
                best = Some((d, c_idx, true));
            }
        }
        best.map(|(_, idx, is_c)| (idx, is_c))
    }

    pub(super) fn trim_sketch(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchTrimParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid trim params: {e}"))?;
        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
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

        sketch.push_undo_snapshot();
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
                match survivors.as_slice() {
                    [(s0, s1)] if s0.distance(a) <= 1e-6 => {
                        rotated_pts.push(*s1);
                    }
                    [(s0, s1)] if s1.distance(b) <= 1e-6 => {
                        rotated_pts.insert(0, *s0);
                        for (after, _) in &mut rotated_arcs {
                            *after += 1;
                        }
                    }
                    [(s0, s1), (s2, s3)] => {
                        let _ = (s0, s3);
                        rotated_pts.push(*s1);
                        rotated_pts.insert(0, *s2);
                        for (after, _) in &mut rotated_arcs {
                            *after += 1;
                        }
                    }
                    _ => {}
                }
                sketch.points = rotated_pts;
                sketch.arcs = rotated_arcs;
                sketch.contour_closed = false;
                sketch.constraints.clear();
                sketch.pending_constraint_bindings.clear();
            } else if n == 2 {
                if let Some(&(s0, s1)) = survivors.first() {
                    sketch.points = vec![s0, s1];
                }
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

    /// Extend one end of a contour segment along its own line to the nearest segment ahead.
    pub(super) fn extend_sketch(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchExtendParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid extend params: {e}"))?;
        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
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
            let why = cadio_kernel::extend_to_first_intersection(a, b, true, &others)
                .err()
                .map(|error| error.words().to_owned())
                .unwrap_or_else(|| "nothing lies ahead of either end".to_owned());
            return Err(format!("segment {seg_idx} cannot be extended: {why}"));
        };
        if distance <= 1e-6 {
            return Err(format!("segment {seg_idx} already meets its neighbour"));
        }

        sketch.push_undo_snapshot();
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
            sketch.re_solve(None);
        }
        Ok(json!({
            "segment": seg_idx,
            "construction": parsed.construction,
            "from": [clean_sketch_zero(if extend_end { b.x } else { a.x }), clean_sketch_zero(if extend_end { b.y } else { a.y })],
            "to": [clean_sketch_zero(meeting.x), clean_sketch_zero(meeting.y)],
        }))
    }

    pub(super) fn fillet_sketch(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchFilletParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid fillet params: {e}"))?;
        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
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
        let corner = Sketch::shared_corner(first, second)?;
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

    pub(super) fn chamfer_sketch(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchChamferParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid chamfer params: {e}"))?;
        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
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
        let corner = Sketch::shared_corner(first, second)?;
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

    /// Mirror the selected sketch geometry, or the whole contour, across a reference line.
    pub(super) fn mirror_sketch(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchMirrorParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid mirror params: {e}"))?;
        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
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

        sketch.push_undo_snapshot();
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

    /// Re-solve the active sketch's 2D constraint system with optional `SolveOptions` overrides.
    pub(super) fn solve_active_sketch(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchSolveParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid sketch.solve params: {e}"))?;
        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
        let mut opts = cadio_kernel::constraint::SolveOptions::default();
        if let Some(iters) = parsed.max_iterations {
            opts.max_iterations = iters.max(1);
        }
        if let Some(tol) = parsed.tolerance
            && tol.is_finite()
            && tol > 0.0
        {
            opts.tolerance = tol;
        }
        let report = sketch_constraints::solve_constraints_with_options(
            &mut sketch.points,
            &mut sketch.arcs,
            &sketch.constraints,
            &[],
            None,
            &opts,
        );
        sketch.solve_report = report.clone();
        Ok(json!({
            "status": sketch_constraints::constraint_status_label(report.status),
            "dof": report.dof,
            "rank": report.rank,
            "residual": report.residual,
            "iterations": report.iterations,
            "conflicting_constraints": report.conflicting_constraints,
        }))
    }

    /// Validate and append a 2D NURBS/B-spline curve to the active sketch.
    pub(super) fn add_sketch_spline(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchAddSplineParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid sketch.add_spline params: {e}"))?;
        let spline = crate::session::builtin::build_validated_sketch_spline(&parsed)?;
        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
        let sampled_points = spline.sample(32).len();
        let degree = spline.degree;
        let control_points = spline.control_points.len();
        sketch.push_undo_snapshot();
        let index = sketch.splines.len();
        sketch.splines.push(spline);
        Ok(json!({
            "index": index,
            "degree": degree,
            "control_points": control_points,
            "sampled_points": sampled_points,
        }))
    }

    /// Duplicate active contour segments, contours, splines, or construction lines in a linear pattern.
    pub(super) fn pattern_sketch_linear(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchPatternLinearParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid sketch.pattern_linear params: {e}"))?;
        let copies = apply_sketch_pattern(
            self.sketch
                .as_mut()
                .ok_or_else(|| "no active sketch".to_owned())?,
            parsed.segments.as_deref(),
            |pts| {
                sketch_constraints::pattern_points_linear(
                    pts,
                    parsed.direction,
                    parsed.count,
                    parsed.spacing,
                )
            },
        )?;
        let sketch = self.sketch.as_ref().expect("active sketch checked above");
        Ok(json!({
            "copies": copies,
            "total_contours": sketch.extra_contours.len(),
            "total_splines": sketch.splines.len(),
            "total_construction": sketch.construction_lines.len(),
        }))
    }

    /// Duplicate active contour segments, contours, splines, or construction lines circularly.
    pub(super) fn pattern_sketch_circular(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchPatternCircularParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid sketch.pattern_circular params: {e}"))?;
        let copies = apply_sketch_pattern(
            self.sketch
                .as_mut()
                .ok_or_else(|| "no active sketch".to_owned())?,
            parsed.segments.as_deref(),
            |pts| {
                sketch_constraints::pattern_points_circular(
                    pts,
                    parsed.center,
                    parsed.count,
                    parsed.angle_degrees,
                )
            },
        )?;
        let sketch = self.sketch.as_ref().expect("active sketch checked above");
        Ok(json!({
            "copies": copies,
            "total_contours": sketch.extra_contours.len(),
            "total_splines": sketch.splines.len(),
            "total_construction": sketch.construction_lines.len(),
        }))
    }

    /// Project a specific 3D `(entity, edge)` onto the active sketch plane as an associative dashed reference link.
    pub(super) fn project_sketch_edge(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchProjectEdgeParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid sketch.project_edge params: {e}"))?;
        let prev_len = self
            .sketch
            .as_ref()
            .ok_or_else(|| "no active sketch".to_owned())?
            .projected_edges
            .len();
        let out = self.project_reference_geometry(Some(&parsed.entity), Some(parsed.edge))?;
        let sketch = self.sketch.as_mut().expect("active sketch checked above");
        let pts = sketch
            .projected_edges
            .get(prev_len)
            .or_else(|| sketch.projected_edges.last())
            .map(|e| e.points.clone())
            .filter(|pts| !pts.is_empty())
            .unwrap_or_else(|| vec![cadio_model::Point2::new(0.0, 0.0)]);
        let segments: Vec<cadio_model::Segment> = pts
            .windows(2)
            .filter(|w| w[0].distance(w[1]) > 1e-6)
            .map(|w| cadio_model::Segment::Line {
                from: w[0],
                to: w[1],
            })
            .collect();
        let link = cadio_model::ProjectedEdgeLink::new(
            Some(format!("{}:{}", parsed.entity, parsed.edge)),
            parsed.entity.clone(),
            parsed.edge,
            pts,
            segments,
        )?;
        if !sketch
            .projected_edge_links
            .iter()
            .any(|existing| existing.entity == link.entity && existing.edge == link.edge)
        {
            sketch.projected_edge_links.push(link.clone());
        }
        Ok(json!({
            "entity": parsed.entity,
            "edge": parsed.edge,
            "projected": out["projected"],
            "circles": out["circles"],
            "link": link,
        }))
    }

    pub(super) fn project_picked_geometry(&mut self, params: &Value) -> Result<Value, String> {
        let parsed: crate::session::builtin::SketchProjectPickedParams =
            serde_json::from_value(params.clone())
                .map_err(|e| format!("invalid project_picked params: {e}"))?;
        if parsed.face.is_some() && parsed.edge.is_some() {
            return Err("specify either `face` or `edge`, not both".to_owned());
        }
        if (parsed.face.is_some() || parsed.edge.is_some()) && parsed.entity.is_none() {
            return Err("specify `entity` when projecting a specific `face` or `edge`".to_owned());
        }
        let (plane, edit_id) = {
            let Some(sketch) = self.sketch.as_ref() else {
                return Err("no active sketch".to_owned());
            };
            (
                sketch.plane,
                sketch.edit_target.as_ref().map(|t| t.id.clone()),
            )
        };

        enum PickTarget {
            Face(String, usize),
            Edge(String, usize),
            Entity(String),
        }

        let target = if let Some(entity) = parsed.entity.clone() {
            if let Some(face) = parsed.face {
                PickTarget::Face(entity, face)
            } else if let Some(edge) = parsed.edge {
                PickTarget::Edge(entity, edge)
            } else {
                PickTarget::Entity(entity)
            }
        } else {
            let pick = self
                .session
                .view()
                .selection()
                .picks()
                .iter()
                .rev()
                .find(|p| {
                    let ent = p.entity.to_string();
                    edit_id.as_deref() != Some(ent.as_str())
                        && matches!(
                            p.kind,
                            cadio_viewer::PickKind::Face | cadio_viewer::PickKind::Edge
                        )
                })
                .cloned()
                .ok_or_else(|| {
                    "pick a 3D body face or edge first, or specify `entity` and `face`/`edge`"
                        .to_owned()
                })?;
            match pick.kind {
                cadio_viewer::PickKind::Face => {
                    PickTarget::Face(pick.entity.to_string(), pick.index)
                }
                cadio_viewer::PickKind::Edge => {
                    PickTarget::Edge(pick.entity.to_string(), pick.index)
                }
            }
        };

        let origin = [plane.origin.x, plane.origin.y, plane.origin.z];
        let u_axis = [plane.x_axis.x, plane.x_axis.y, plane.x_axis.z];
        let py = plane.y_axis();
        let v_axis = [py.x, py.y, py.z];

        let mut new_refs: Vec<ProjectedEdgeRef> = Vec::new();
        let mut new_circles: Vec<cadio_model::Point2> = Vec::new();
        let mut references: Vec<ProjectedReference> = Vec::new();

        let (out_entity, out_face, out_edge) = match target {
            PickTarget::Face(entity_id, face_idx) => {
                let curves = crate::session::measure::face_boundary_curves_world(
                    &self.session,
                    &entity_id,
                    face_idx,
                )?;
                for curve in curves {
                    match curve {
                        crate::session::measure::FaceBoundaryCurve::Line { from, to } => {
                            let projected = project_3d_line_to_sketch(
                                origin,
                                u_axis,
                                v_axis,
                                [from.x, from.y, from.z],
                                [to.x, to.y, to.z],
                            );
                            if let ProjectedReference::ProjectedSegment { a, b } = projected
                                && a.distance(b) >= 1e-4
                            {
                                let pts2d = vec![a, b];
                                if !new_refs.iter().any(|existing| {
                                    projected_segments_match(&existing.points, &pts2d)
                                }) {
                                    new_refs.push(ProjectedEdgeRef {
                                        points: pts2d,
                                        arc_center: None,
                                    });
                                }
                                references.push(projected);
                            }
                        }
                        crate::session::measure::FaceBoundaryCurve::Circle {
                            centre,
                            normal,
                            radius,
                            samples,
                        } => {
                            let arc_ref = project_3d_circle_to_sketch(
                                origin,
                                u_axis,
                                v_axis,
                                [centre.x, centre.y, centre.z],
                                [normal.x, normal.y, normal.z],
                                radius,
                            );
                            let mut pts2d: Vec<cadio_model::Point2> = samples
                                .into_iter()
                                .map(|p| {
                                    let p2 = plane.to_2d(p);
                                    cadio_model::Point2::new(
                                        clean_sketch_zero(p2.x),
                                        clean_sketch_zero(p2.y),
                                    )
                                })
                                .collect();
                            pts2d.dedup_by(|a, b| a.distance(*b) <= 1e-6);
                            let arc_center = match arc_ref {
                                Some(ProjectedReference::ProjectedCircle { center, radius }) => {
                                    if !new_circles.iter().any(|c| c.distance(center) <= 1e-4) {
                                        new_circles.push(center);
                                    }
                                    references.push(ProjectedReference::ProjectedCircle {
                                        center,
                                        radius,
                                    });
                                    Some((center, radius))
                                }
                                _ => None,
                            };
                            let span_ok = pts2d.len() >= 2
                                && pts2d.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>()
                                    >= 1e-4;
                            if span_ok
                                && !new_refs.iter().any(|existing| {
                                    projected_segments_match(&existing.points, &pts2d)
                                })
                            {
                                new_refs.push(ProjectedEdgeRef {
                                    points: pts2d,
                                    arc_center,
                                });
                            }
                        }
                        crate::session::measure::FaceBoundaryCurve::Sampled { samples } => {
                            let mut pts2d: Vec<cadio_model::Point2> = samples
                                .into_iter()
                                .map(|p| {
                                    let p2 = plane.to_2d(p);
                                    cadio_model::Point2::new(
                                        clean_sketch_zero(p2.x),
                                        clean_sketch_zero(p2.y),
                                    )
                                })
                                .collect();
                            pts2d.dedup_by(|a, b| a.distance(*b) <= 1e-6);
                            let span_ok = pts2d.len() >= 2
                                && pts2d.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>()
                                    >= 1e-4;
                            if span_ok
                                && !new_refs.iter().any(|existing| {
                                    projected_segments_match(&existing.points, &pts2d)
                                })
                            {
                                new_refs.push(ProjectedEdgeRef {
                                    points: pts2d,
                                    arc_center: None,
                                });
                            }
                        }
                    }
                }
                if new_refs.is_empty() && new_circles.is_empty() {
                    return Err(format!(
                        "face {face_idx} on `{entity_id}` projects to zero-length geometry on the active sketch plane"
                    ));
                }
                (Some(entity_id), Some(face_idx), None::<usize>)
            }
            PickTarget::Edge(entity_id, edge_idx) => {
                let out = self.project_reference_geometry(Some(&entity_id), Some(edge_idx))?;
                return Ok(json!({
                    "entity": entity_id,
                    "face": serde_json::Value::Null,
                    "edge": edge_idx,
                    "projected": out["projected"],
                    "circles": out["circles"],
                    "references": out["references"],
                }));
            }
            PickTarget::Entity(entity_id) => {
                let out = self.project_reference_geometry(Some(&entity_id), None)?;
                return Ok(json!({
                    "entity": entity_id,
                    "face": serde_json::Value::Null,
                    "edge": serde_json::Value::Null,
                    "projected": out["projected"],
                    "circles": out["circles"],
                    "references": out["references"],
                }));
            }
        };

        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
        for edge in new_refs {
            if !sketch
                .projected_edges
                .iter()
                .any(|existing| projected_segments_match(&existing.points, &edge.points))
            {
                sketch.projected_edges.push(edge);
            }
        }
        for center in new_circles {
            if !sketch
                .projected_circles
                .iter()
                .any(|existing| existing.distance(center) <= 1e-4)
            {
                sketch.projected_circles.push(center);
            }
        }
        Ok(json!({
            "entity": out_entity,
            "face": out_face,
            "edge": out_edge,
            "projected": sketch.projected_edges.len(),
            "circles": sketch.projected_circles.len(),
            "references": references,
        }))
    }

    pub(super) fn select_sketch_segment(
        &mut self,
        segment: Option<usize>,
        clear: bool,
    ) -> Result<(), String> {
        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
        if clear {
            sketch.selected_segments.clear();
            return Ok(());
        }
        if let Some(seg) = segment {
            let count = sketch.segment_count();
            if seg >= count {
                return Err(format!(
                    "segment index {seg} is out of bounds for {count} segments"
                ));
            }
            if let Some(pos) = sketch.selected_segments.iter().position(|&s| s == seg) {
                sketch.selected_segments.remove(pos);
            } else {
                sketch.selected_segments.push(seg);
            }
        }
        Ok(())
    }

    pub(super) fn constrain_sketch(&mut self, params: &Value) -> Result<Value, String> {
        let Some(sketch) = self.sketch.as_mut() else {
            return Err("no active sketch".to_owned());
        };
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
                    let other_arc = sketch.selected_segments.iter().rev().copied().find(|&seg| {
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
                let value = param_val.ok_or_else(|| {
                    "`distance` constraint requires a positive `value`".to_owned()
                })?;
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
                            "select one straight segment and one arc segment for `tangent`"
                                .to_owned(),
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
            other => return Err(format!("unknown constraint kind `{other}`")),
        };

        sketch_constraints::validate_constraint(
            kind,
            &sketch.points,
            &sketch.arcs,
            &sketch.projected_circles,
        )?;

        sketch.push_undo_snapshot();
        if let Some(pos) = sketch
            .constraints
            .iter()
            .position(|c| same_constraint_target(c.kind, kind))
        {
            sketch.constraints[pos].kind = kind;
            sketch.pending_constraint_bindings.remove(&pos);
        } else {
            sketch.constraints.push(SketchConstraint::new(kind));
        }
        sketch.re_solve(None);
        Ok(json!({
            "count": sketch.constraints.len(),
            "status": sketch.constraint_status_text(),
            "dof": sketch.solve_report.dof,
            "residual": sketch.solve_report.residual,
        }))
    }

    /// Close the outline and make (or update in-place) a body of it, or say why it is not a region.
    pub(super) fn sketch_close(
        &mut self,
        cx: &mut App,
    ) -> Result<super::CallOutcome, super::CommandError> {
        let Some(sketch) = self.sketch.clone() else {
            return Err(super::CommandError::Refused(
                "nothing is being drawn".to_owned(),
            ));
        };
        let closed_arcs = sketch.points.len() == 2 && sketch.arcs.len() >= 2;
        if sketch.points.len() < 3 && !closed_arcs {
            let why = if !sketch.construction_lines.is_empty() || !sketch.projected_edges.is_empty()
            {
                "a solid profile requires at least three contour points (construction and projected edges are excluded)".to_owned()
            } else {
                "an outline needs three points before it can be a body".to_owned()
            };
            self.last_outcome = Some(Outcome::Refused(why.clone()));
            return Err(super::CommandError::Refused(why));
        }
        if !sketch.constraints.is_empty()
            && matches!(
                sketch.solve_report.status,
                ConstraintStatus::OverConstrained
            )
        {
            let conflicting = sketch.solve_report.conflicting_constraints.clone();
            let named = if conflicting.is_empty() {
                String::new()
            } else {
                format!(
                    " (conflicting constraints {})",
                    conflicting
                        .iter()
                        .map(usize::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            let why = format!(
                "sketch constraints are over-constrained (residual {:.3}){named}; resolve conflicts before closing",
                sketch.solve_report.residual
            );
            self.last_outcome = Some(Outcome::Refused(why.clone()));
            return Err(super::CommandError::Refused(why));
        }
        for constraint in &sketch.constraints {
            if let Err(why) = sketch_constraints::validate_persisted_constraint(
                constraint.kind,
                &sketch.points,
                &sketch.arcs,
            ) {
                self.last_outcome = Some(Outcome::Refused(why.clone()));
                return Err(super::CommandError::Refused(why));
            }
        }

        let points_json: Vec<Value> = sketch
            .points
            .iter()
            .map(|point| json!([point.x, point.y]))
            .collect();
        let arcs_json: Vec<Value> = sketch
            .arcs
            .iter()
            .map(|(after, through)| json!({ "after": after, "through": [through.x, through.y] }))
            .collect();

        if let Some(target) = &sketch.edit_target {
            let had_constraints = !self.session.sketch_constraints(&target.id).is_empty();
            let (natural_width, natural_height) = points_span(&sketch.points);
            let orig_depth = target.original_below + target.original_above;
            let (below, above) = if (f64::from(sketch.depth) - orig_depth).abs() <= 1e-6 {
                (target.original_below, target.original_above)
            } else {
                let half = f64::from(sketch.depth) * 0.5;
                (half, half)
            };
            let mut params = json!({
                "points": points_json,
                "arcs": arcs_json,
                "width": natural_width,
                "height": natural_height,
                "below": below,
                "above": above,
                "plane": sketch.plane_name,
                "dimensions": target.dimensions,
            });
            if !target.holes.is_empty() {
                params["holes"] = Value::Array(target.holes.clone());
            }
            let mut outcome = self.call(
                "doc.set_params",
                json!({ "id": target.id, "params": params }),
                cx,
            )?;
            if !sketch.constraints.is_empty() || had_constraints {
                outcome = self.call(
                    "doc.set_constraints",
                    json!({ "id": target.id, "constraints": sketch.constraints }),
                    cx,
                )?;
                self.session.coalesce_last_undo_step();
            }
            if !sketch.pending_constraint_bindings.is_empty()
                && let Some(rec_id) = self
                    .session
                    .program()
                    .iter()
                    .rev()
                    .find(|r| {
                        r.command == "doc.set_constraints"
                            && r.params.get("id").and_then(Value::as_str)
                                == Some(target.id.as_str())
                    })
                    .map(|r| r.id.clone())
            {
                for (&c_idx, expr) in &sketch.pending_constraint_bindings {
                    self.call(
                        "doc.bind_parameter",
                        json!({
                            "record_id": rec_id,
                            "field": format!("constraints[{c_idx}].value"),
                            "expr": expr,
                        }),
                        cx,
                    )?;
                    self.session.coalesce_last_undo_step();
                }
            }
            for (extra_pts, extra_arcs) in &sketch.extra_contours {
                let extra_closed_arcs = extra_pts.len() == 2 && extra_arcs.len() >= 2;
                if extra_pts.len() < 3 && !extra_closed_arcs {
                    continue;
                }
                let ep: Vec<Value> = extra_pts.iter().map(|p| json!([p.x, p.y])).collect();
                let ea: Vec<Value> = extra_arcs
                    .iter()
                    .map(|(after, through)| json!({ "after": after, "through": [through.x, through.y] }))
                    .collect();
                let extra_at = match &sketch.face_host {
                    Some(host) => host.face_offset + host.outward_sign * ((below + above) * 0.5),
                    None => 0.0,
                };
                self.call(
                    cadio_model::commands::CREATE_PROFILE,
                    json!({
                        "points": ep,
                        "arcs": ea,
                        "below": below,
                        "above": above,
                        "plane": sketch.plane_name,
                        "at": extra_at,
                    }),
                    cx,
                )?;
                self.session.coalesce_last_undo_step();
            }
            self.sketch = None;
            if let Some(prev) = sketch.previous_camera {
                *self.session.view_mut().camera_mut() = prev;
                self.needs_fit = false;
                self.sync_gpu_render_state();
            }
            return Ok(outcome);
        }

        let had_bodies = !self.session.features().is_empty();
        let half = sketch.depth as f64 * 0.5;
        let at = match &sketch.face_host {
            Some(host) => host.face_offset + host.outward_sign * half,
            None => 0.0,
        };
        let params = json!({
            "points": points_json,
            "arcs": arcs_json,
            "below": half,
            "above": half,
            "plane": sketch.plane_name,
            "at": at,
        });
        let mut outcome = self.call(cadio_model::commands::CREATE_PROFILE, params, cx)?;
        if let Some(created_id) = outcome
            .result
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            && !sketch.constraints.is_empty()
        {
            outcome = self.call(
                "doc.set_constraints",
                json!({ "id": created_id, "constraints": sketch.constraints }),
                cx,
            )?;
            self.session.coalesce_last_undo_step();
            if !sketch.pending_constraint_bindings.is_empty()
                && let Some(rec_id) = self
                    .session
                    .program()
                    .iter()
                    .rev()
                    .find(|r| {
                        r.command == "doc.set_constraints"
                            && r.params.get("id").and_then(Value::as_str)
                                == Some(created_id.as_str())
                    })
                    .map(|r| r.id.clone())
            {
                for (&c_idx, expr) in &sketch.pending_constraint_bindings {
                    self.call(
                        "doc.bind_parameter",
                        json!({
                            "record_id": rec_id,
                            "field": format!("constraints[{c_idx}].value"),
                            "expr": expr,
                        }),
                        cx,
                    )?;
                    self.session.coalesce_last_undo_step();
                }
            }
        }
        for (extra_pts, extra_arcs) in &sketch.extra_contours {
            let extra_closed_arcs = extra_pts.len() == 2 && extra_arcs.len() >= 2;
            if extra_pts.len() < 3 && !extra_closed_arcs {
                continue;
            }
            let ep: Vec<Value> = extra_pts.iter().map(|p| json!([p.x, p.y])).collect();
            let ea: Vec<Value> = extra_arcs
                .iter()
                .map(
                    |(after, through)| json!({ "after": after, "through": [through.x, through.y] }),
                )
                .collect();
            self.call(
                cadio_model::commands::CREATE_PROFILE,
                json!({
                    "points": ep,
                    "arcs": ea,
                    "below": half,
                    "above": half,
                    "plane": sketch.plane_name,
                    "at": at,
                }),
                cx,
            )?;
            self.session.coalesce_last_undo_step();
        }
        self.sketch = None;
        if let Some(prev) = sketch.previous_camera {
            let cam = self.session.view_mut().camera_mut();
            if had_bodies {
                *cam = prev;
                self.needs_fit = false;
            } else {
                let yaw = prev.yaw();
                let pitch = prev.pitch();
                let proj = prev.projection();
                // Restore pre-sketch orientation/projection while keeping fresh bounds fit on empty doc.
                let angle_dir = Vec3::new(
                    pitch.cos() * yaw.sin(),
                    pitch.sin(),
                    pitch.cos() * yaw.cos(),
                );
                let target = cam.target();
                cam.set_projection(proj);
                cam.look_normal_to(target, angle_dir);
            }
            self.sync_gpu_render_state();
        }
        Ok(outcome)
    }

    pub(super) fn handle_sketch_key_down(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(sketch) = self.sketch.as_ref() else {
            return false;
        };
        let has_typed = !sketch.typed.is_empty() || sketch.editing_constraint.is_some();
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => {
                if has_typed {
                    if let Some(s) = self.sketch.as_mut() {
                        s.typed.clear();
                        s.editing_constraint = None;
                        s.typed_replace = false;
                    }
                } else {
                    let _ = self.call("sketch.cancel", json!({}), cx);
                }
                cx.notify();
                true
            }
            "enter" | "return" => {
                if !sketch.typed.is_empty() {
                    let value = sketch.typed.clone();
                    let _ = self.call(
                        "sketch.input",
                        json!({ "value": value, "commit": true }),
                        cx,
                    );
                } else {
                    let _ = self.sketch_close(cx);
                }
                cx.notify();
                true
            }
            "backspace" => {
                if self.sketch_undo_point() {
                    cx.notify();
                }
                true
            }
            _ => {
                if let Some(text) = event.keystroke.key_char.as_deref()
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.platform
                    && !event.keystroke.modifiers.alt
                    && let Some(ch) = text.chars().next()
                    && text.chars().count() == 1
                {
                    let accepted_start = ch.is_ascii_digit() || ch == '.' || ch == '-' || ch == '=';
                    let is_formula = sketch.typed.starts_with('=') && !sketch.typed_replace;
                    let accepted_cont = accepted_start
                        || (is_formula && !ch.is_control())
                        || (!sketch.typed.is_empty() && matches!(ch, ',' | 'x' | 'X' | ' '));
                    if accepted_cont {
                        if let Some(s) = self.sketch.as_mut() {
                            if s.typed_replace {
                                s.typed.clear();
                                s.typed_replace = false;
                            }
                            s.typed.push(ch);
                        }
                        cx.notify();
                        return true;
                    }
                }
                false
            }
        }
    }

    pub(super) fn handle_sketch_action(&mut self, shortcut: &str, cx: &mut Context<Self>) -> bool {
        let Some(sketch) = self.sketch.as_ref() else {
            return false;
        };
        let has_typed = !sketch.typed.is_empty() || sketch.editing_constraint.is_some();
        match shortcut {
            "escape" => {
                if has_typed {
                    if let Some(s) = self.sketch.as_mut() {
                        s.typed.clear();
                        s.editing_constraint = None;
                        s.typed_replace = false;
                    }
                } else {
                    let _ = self.call("sketch.cancel", json!({}), cx);
                }
                cx.notify();
                true
            }
            "enter" => {
                if !sketch.typed.is_empty() {
                    let value = sketch.typed.clone();
                    let _ = self.call(
                        "sketch.input",
                        json!({ "value": value, "commit": true }),
                        cx,
                    );
                } else {
                    let _ = self.sketch_close(cx);
                }
                cx.notify();
                true
            }
            "x" if !sketch.typed.is_empty() => {
                if let Some(s) = self.sketch.as_mut() {
                    s.typed.push('x');
                }
                cx.notify();
                true
            }
            key if sketch.typed.starts_with('=') && key.chars().count() == 1 => {
                if let Some(s) = self.sketch.as_mut() {
                    s.typed.push_str(key);
                }
                cx.notify();
                true
            }
            _ => false,
        }
    }

    pub(super) fn sketch_bar(
        &self,
        t: &Tokens,
        viewport_w: f32,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let sketch = self.sketch.as_ref()?;
        let points = sketch.points.len();
        let arcs = sketch.arcs.len();
        let armed = sketch.arc_armed;
        let grid_snap = sketch.grid_snap;
        let auto_constrain = sketch.auto_constrain;
        let construction_mode = sketch.construction_mode;
        let depth = sketch.depth;
        let next = next_depth(depth);
        let active_tool = sketch.tool;
        let active_plane = sketch.plane_name.as_str();
        let unit = self.session.unit().as_str();
        let snap = sketch.snap;
        let can_undo = !sketch.typed.is_empty()
            || armed
            || points > 0
            || !sketch.tool_anchors.is_empty()
            || !sketch.undo_snapshots.is_empty()
            || (construction_mode && !sketch.construction_lines.is_empty());
        let can_switch_plane = sketch.face_host.is_none()
            && sketch.edit_target.is_none()
            && points == 0
            && sketch.tool_anchors.is_empty();

        let pill = |name: &'static str, label: String, active: bool| {
            div()
                .id(name)
                .px(px(5.))
                .h(px(t.control_height))
                .flex()
                .items_center()
                .rounded(px(t.radius_control))
                .bg(if active { t.accent_soft } else { t.chip })
                .text_size(px(t.text_micro))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active { t.accent_ink } else { t.ink })
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(label)
        };

        let readout_text = match sketch.cursor {
            Some(c) => format!(
                "{:.1}, {:.1} {unit}",
                clean_sketch_zero(c.x),
                clean_sketch_zero(c.y)
            ),
            None => format!("-- {unit}"),
        };
        let count_text = match (arcs, sketch.construction_lines.len()) {
            (0, 0) => format!("{points} pts"),
            (many, 0) => format!("{points}p·{many}a"),
            (0, c) => format!("{points}p·{c}c"),
            (many, c) => format!("{points}p·{many}a·{c}c"),
        };

        let mut row1 = div().flex().items_center().gap(px(4.)).w_full().child(
            icon(super::icons::CadioIcon::SketchPen)
                .xsmall()
                .text_color(t.accent_ink),
        );

        if let Some(target) = &sketch.edit_target {
            row1 = row1.child(
                div()
                    .px(px(5.))
                    .h(px(t.control_height))
                    .flex()
                    .items_center()
                    .rounded(px(t.radius_chip))
                    .bg(t.accent_soft)
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.accent_ink)
                    .child(format!("Edit {}", target.id)),
            );
        } else if let Some(host) = &sketch.face_host {
            row1 = row1.child(
                div()
                    .px(px(5.))
                    .h(px(t.control_height))
                    .flex()
                    .items_center()
                    .rounded(px(t.radius_chip))
                    .bg(t.accent_soft)
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.accent_ink)
                    .child(host.label.clone()),
            );
        } else if can_switch_plane {
            for (handle_name, plane_code, label) in [
                ("sketch:plane:xy", "xy", "XY"),
                ("sketch:plane:xz", "xz", "XZ"),
                ("sketch:plane:yz", "yz", "YZ"),
            ] {
                let code = plane_code;
                row1 = row1.child(named_command(
                    handle_name,
                    "sketch.plane",
                    json!({ "plane": code }),
                    pill(handle_name, label.to_owned(), active_plane == code).on_click(
                        cx.listener(move |this, _, _, cx| {
                            let _ = this.call("sketch.plane", json!({ "plane": code }), cx);
                            cx.notify();
                        }),
                    ),
                ));
            }
        } else {
            row1 = row1.child(
                div()
                    .px(px(5.))
                    .h(px(t.control_height))
                    .flex()
                    .items_center()
                    .rounded(px(t.radius_chip))
                    .bg(t.chip)
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.ink)
                    .child(active_plane.to_ascii_uppercase()),
            );
        }

        row1 = row1
            .child(named(
                "sketch:readout",
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(t.text_micro))
                    .text_color(t.dim)
                    .child(readout_text)
                    .children(snap.map(|kind| {
                        div()
                            .px(px(4.))
                            .rounded(px(t.radius_chip))
                            .bg(t.chip)
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ok)
                            .child(snap_badge(kind))
                    })),
            ))
            // The live inference cue, in the same word the inspector and the status bar use, so a
            // test can read what a person is being offered before they click.
            .child(named(
                "sketch:snap_preview",
                div()
                    .px(px(4.))
                    .h(px(t.control_height))
                    .flex()
                    .items_center()
                    .rounded(px(t.radius_chip))
                    .bg(if snap.is_some() {
                        t.accent_soft
                    } else {
                        t.chip
                    })
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if snap.is_some() { t.accent_ink } else { t.dim })
                    .child(sketch.snap_preview().unwrap_or("none").to_owned()),
            ))
            .child(named(
                "sketch:dof",
                div()
                    .px(px(4.))
                    .h(px(t.control_height))
                    .flex()
                    .items_center()
                    .rounded(px(t.radius_chip))
                    .bg(t.chip)
                    .border_1()
                    .border_color(t.rule)
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(match sketch.solve_report.status {
                        ConstraintStatus::OverConstrained => t.axis_x,
                        ConstraintStatus::FullyConstrained => t.ok,
                        ConstraintStatus::UnderConstrained(_) => t.warning,
                    })
                    .child(format!("DOF {}", sketch.solve_report.dof)),
            ))
            .child(named(
                "sketch:constraint_state",
                div()
                    .px(px(4.))
                    .h(px(t.control_height))
                    .flex()
                    .items_center()
                    .text_size(px(t.text_micro))
                    .text_color(t.dim)
                    .child(
                        match sketch.solve_report.status {
                            ConstraintStatus::OverConstrained => "over_constrained",
                            ConstraintStatus::FullyConstrained => "fully_constrained",
                            ConstraintStatus::UnderConstrained(_) => "under_constrained",
                        }
                        .to_owned(),
                    ),
            ))
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(t.text_micro))
                    .text_color(t.muted)
                    .child(if armed {
                        format!("{count_text}·arc")
                    } else {
                        count_text
                    }),
            )
            .child(named_command(
                "sketch:undo",
                "sketch.undo_point",
                json!({}),
                pill("sketch:undo", "Undo".to_owned(), false)
                    .opacity(if can_undo { 1.0 } else { 0.45 })
                    .on_click(cx.listener(|this, _, _, cx| {
                        let _ = this.call("sketch.undo_point", json!({}), cx);
                        cx.notify();
                    })),
            ));

        let tool_btn = |handle_name: &'static str, tool: SketchTool| {
            let code = tool.as_str();
            named_command(
                handle_name,
                "sketch.tool",
                json!({ "tool": code }),
                pill(handle_name, tool.label().to_owned(), active_tool == tool).on_click(
                    cx.listener(move |this, _, _, cx| {
                        let _ = this.call("sketch.tool", json!({ "tool": code }), cx);
                        cx.notify();
                    }),
                ),
            )
        };

        let row2 = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .w_full()
            .child(tool_btn("sketch:tool:line", SketchTool::Line))
            .child(tool_btn("sketch:tool:rect", SketchTool::Rectangle))
            .child(tool_btn("sketch:tool:center_rect", SketchTool::CenterRect))
            .child(tool_btn("sketch:tool:slot", SketchTool::Slot))
            .child(tool_btn("sketch:tool:circle", SketchTool::Circle))
            .child(named_command(
                "sketch:arc",
                "sketch.arc",
                json!({}),
                pill(
                    "sketch:arc",
                    if armed {
                        "Arc ●".to_owned()
                    } else {
                        "Arc".to_owned()
                    },
                    armed,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let _ = this.call("sketch.arc", json!({}), cx);
                    cx.notify();
                })),
            ));

        let sel = &sketch.selected_segments;
        let last_seg = sel.last().copied();
        let prev_seg = sel.len().checked_sub(2).map(|i| sel[i]);
        let h_params = match last_seg {
            Some(s) => json!({ "kind": "horizontal", "segment": s }),
            None => json!({ "kind": "horizontal" }),
        };
        let v_params = match last_seg {
            Some(s) => json!({ "kind": "vertical", "segment": s }),
            None => json!({ "kind": "vertical" }),
        };
        let eq_params = match (prev_seg, last_seg) {
            (Some(a), Some(b)) => json!({ "kind": "equal", "segment": a, "other_segment": b }),
            _ => json!({ "kind": "equal" }),
        };
        let arc_segs: Vec<usize> = sel
            .iter()
            .copied()
            .filter(|seg| sketch.arcs.iter().any(|(after, _)| after == seg))
            .collect();
        let straight_segs: Vec<usize> = sel
            .iter()
            .copied()
            .filter(|seg| !sketch.arcs.iter().any(|(after, _)| after == seg))
            .collect();
        let conc_params = match arc_segs.as_slice() {
            [a, b, ..] => json!({ "kind": "concentric", "segment": a, "other_segment": b }),
            [a] if !sketch.projected_circles.is_empty() => {
                json!({ "kind": "concentric", "segment": a, "projected_index": 0 })
            }
            [a] => json!({ "kind": "concentric", "segment": a }),
            _ => json!({ "kind": "concentric" }),
        };
        let par_params = match (prev_seg, last_seg) {
            (Some(a), Some(b)) => json!({ "kind": "parallel", "segment": a, "other_segment": b }),
            _ => json!({ "kind": "parallel" }),
        };
        let perp_params = match (prev_seg, last_seg) {
            (Some(a), Some(b)) => {
                json!({ "kind": "perpendicular", "segment": a, "other_segment": b })
            }
            _ => json!({ "kind": "perpendicular" }),
        };
        let fixed_vertex = last_seg
            .and_then(|s| sketch.segment_endpoints(s).map(|(a, _)| a))
            .or_else(|| (!sketch.points.is_empty()).then_some(0));
        let fixed_params = match fixed_vertex {
            Some(vertex) => json!({ "kind": "fixed", "vertex": vertex }),
            None => json!({ "kind": "fixed" }),
        };
        let tan_params = match (straight_segs.last().copied(), arc_segs.last().copied()) {
            (Some(line), Some(arc)) => json!({ "kind": "tangent", "line": line, "arc": arc }),
            _ => json!({ "kind": "tangent" }),
        };
        let typed_dist = if let Some(raw_expr) = sketch.typed.trim().strip_prefix('=') {
            cadio_model::evaluate_expression(raw_expr.trim(), self.session.evaluated_parameters())
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0)
        } else {
            sketch
                .typed
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0)
        };
        let dist_val = typed_dist.or_else(|| last_seg.and_then(|s| sketch.segment_length(s)));
        let dist_params = match (last_seg, dist_val) {
            (Some(s), Some(v)) => json!({ "kind": "distance", "segment": s, "value": v }),
            _ => json!({ "kind": "distance" }),
        };
        let radius_arc = arc_segs
            .last()
            .copied()
            .or_else(|| (sketch.arcs.len() == 1).then(|| sketch.arcs[0].0));
        let radius_val = typed_dist.or_else(|| {
            radius_arc.and_then(|seg| {
                let (from_idx, to_idx) = sketch.segment_endpoints(seg)?;
                let from = *sketch.points.get(from_idx)?;
                let to = *sketch.points.get(to_idx)?;
                let through = sketch.arcs.iter().find(|(a, _)| *a == seg)?.1;
                match cadio_model::Segment::arc_through(from, through, to).ok()? {
                    cadio_model::Segment::Arc { radius, .. } => Some(radius),
                    _ => None,
                }
            })
        });
        let radius_params = match (radius_arc, radius_val) {
            (Some(arc), Some(value)) => json!({ "kind": "radius", "arc": arc, "value": value }),
            _ => json!({ "kind": "radius" }),
        };
        let offset_dist = sketch
            .typed
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && v.abs() >= 1e-6)
            .unwrap_or(1.0);

        let constrain_btn =
            |name: &'static str, label: &'static str, params: Value, ready: bool| {
                let click_params = params.clone();
                named_command(
                    name,
                    "sketch.constrain",
                    params,
                    pill(name, label.to_owned(), false)
                        .opacity(if ready { 1.0 } else { 0.6 })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.call("sketch.constrain", click_params.clone(), cx);
                            cx.notify();
                        })),
                )
            };

        let row3 = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .w_full()
            .child(named_command(
                "sketch:construction",
                "sketch.construction",
                json!({}),
                pill(
                    "sketch:construction",
                    if construction_mode {
                        "Const ●".to_owned()
                    } else {
                        "Const".to_owned()
                    },
                    construction_mode,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let _ = this.call("sketch.construction", json!({}), cx);
                    cx.notify();
                })),
            ))
            .child(named_command(
                "sketch:project_edges",
                "sketch.project_edges",
                json!({}),
                pill(
                    "sketch:project_edges",
                    "Proj".to_owned(),
                    !sketch.projected_edges.is_empty(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let _ = this.call("sketch.project_edges", json!({}), cx);
                    cx.notify();
                })),
            ))
            .child(named_command(
                "sketch:project_ref",
                "sketch.project_reference",
                json!({}),
                pill(
                    "sketch:project_ref",
                    "Proj 3D".to_owned(),
                    !sketch.projected_edges.is_empty() || !sketch.projected_circles.is_empty(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let _ = this.call("sketch.project_reference", json!({}), cx);
                    cx.notify();
                })),
            ))
            .child(named_command(
                "sketch:offset",
                "sketch.offset",
                json!({ "distance": offset_dist }),
                pill("sketch:offset", "Off".to_owned(), false).on_click(cx.listener(
                    move |this, _, _, cx| {
                        let dist = this
                            .sketch
                            .as_ref()
                            .and_then(|s| s.typed.trim().parse::<f64>().ok())
                            .filter(|v| v.is_finite() && v.abs() >= 1e-6)
                            .unwrap_or(1.0);
                        if this
                            .call("sketch.offset", json!({ "distance": dist }), cx)
                            .is_ok()
                            && let Some(s) = this.sketch.as_mut()
                        {
                            s.typed.clear();
                        }
                        cx.notify();
                    },
                )),
            ));

        let row3b = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .w_full()
            .child(tool_btn("sketch:tool:trim", SketchTool::Trim))
            .child(tool_btn("sketch:tool:mirror", SketchTool::Mirror))
            .child(named_command(
                "sketch:project_pick",
                "sketch.project_picked",
                json!({}),
                pill(
                    "sketch:project_pick",
                    "Proj".to_owned(),
                    !sketch.projected_edges.is_empty() || !sketch.projected_circles.is_empty(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let _ = this.call("sketch.project_picked", json!({}), cx);
                    cx.notify();
                })),
            ));

        let row4 = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .w_full()
            .child(constrain_btn(
                "sketch:constrain:h",
                "H",
                h_params,
                last_seg.is_some(),
            ))
            .child(constrain_btn(
                "sketch:constrain:v",
                "V",
                v_params,
                last_seg.is_some(),
            ))
            .child(constrain_btn(
                "sketch:constrain:eq",
                "=",
                eq_params,
                sel.len() >= 2,
            ))
            .child(constrain_btn(
                "sketch:constrain:concentric",
                "◎",
                conc_params,
                arc_segs.len() >= 2
                    || (arc_segs.len() == 1 && !sketch.projected_circles.is_empty()),
            ))
            .child(constrain_btn(
                "sketch:constrain:dist",
                "Dist",
                dist_params,
                last_seg.is_some() && dist_val.is_some(),
            ))
            .child(constrain_btn(
                "sketch:constrain:parallel",
                "∥",
                par_params,
                sel.len() >= 2,
            ))
            .child(constrain_btn(
                "sketch:constrain:perpendicular",
                "⊥",
                perp_params,
                sel.len() >= 2,
            ))
            .child(constrain_btn(
                "sketch:constrain:fixed",
                "Fix",
                fixed_params,
                fixed_vertex.is_some(),
            ))
            .child(constrain_btn(
                "sketch:constrain:tangent",
                "T",
                tan_params,
                !straight_segs.is_empty() && !arc_segs.is_empty(),
            ))
            .child(constrain_btn(
                "sketch:constrain:radius",
                "R",
                radius_params,
                radius_arc.is_some() && radius_val.is_some(),
            ));

        // The kernel names the minimal conflicting subset; a reader who sees "over-constrained"
        // can then see which constraints make it so.
        let status_text = if sketch.solve_report.conflicting_constraints.is_empty() {
            sketch.constraint_status_text()
        } else {
            format!(
                "{} · conflicts {}",
                sketch.constraint_status_text(),
                sketch
                    .solve_report
                    .conflicting_constraints
                    .iter()
                    .map(usize::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            )
        };
        let status_color = match sketch.solve_report.status {
            ConstraintStatus::OverConstrained => t.axis_x,
            ConstraintStatus::FullyConstrained => t.ok,
            ConstraintStatus::UnderConstrained(_) if !sketch.constraints.is_empty() => t.warning,
            ConstraintStatus::UnderConstrained(_) => t.dim,
        };

        let row5 = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .w_full()
            .child(named(
                "sketch:constraint_status",
                div()
                    .flex()
                    .items_center()
                    .px(px(5.))
                    .h(px(t.control_height))
                    .rounded(px(t.radius_chip))
                    .bg(t.status)
                    .border_1()
                    .border_color(t.rule)
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(status_color)
                    .whitespace_nowrap()
                    .child(status_text),
            ))
            .child(div().flex_1())
            .child(named(
                "sketch:auto_constrain",
                pill(
                    "sketch:auto_constrain",
                    sketch.auto_constrain_badge().to_owned(),
                    auto_constrain,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let next = !this.sketch_auto_constrain();
                    this.set_sketch_auto_constrain(next);
                    cx.notify();
                })),
            ))
            .child(named_command(
                "sketch:snap",
                "sketch.toggle_snap",
                json!({}),
                pill(
                    "sketch:snap",
                    if grid_snap {
                        "Snap 1mm ●".to_owned()
                    } else {
                        "Snap 0.1mm".to_owned()
                    },
                    grid_snap,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let _ = this.call("sketch.toggle_snap", json!({}), cx);
                    cx.notify();
                })),
            ));

        let row6 = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .w_full()
            .child(named_command(
                "sketch:depth",
                "sketch.set_depth",
                json!({ "depth": next }),
                pill("sketch:depth", format!("depth {depth}"), false).on_click(cx.listener(
                    move |this, _, _, cx| {
                        let _ = this.call("sketch.set_depth", json!({ "depth": next }), cx);
                        cx.notify();
                    },
                )),
            ))
            .child(div().flex_1())
            .child(named_command(
                "sketch:close",
                "sketch.close",
                json!({}),
                pill("sketch:close", "Close".to_owned(), false).on_click(cx.listener(
                    |this, _, _, cx| {
                        let _ = this.call("sketch.close", json!({}), cx);
                        cx.notify();
                    },
                )),
            ))
            .child(named_command(
                "sketch:cancel",
                "sketch.cancel",
                json!({}),
                pill("sketch:cancel", "Cancel".to_owned(), false).on_click(cx.listener(
                    |this, _, _, cx| {
                        let _ = this.call("sketch.cancel", json!({}), cx);
                        cx.notify();
                    },
                )),
            ));

        let top_offset = if viewport_w > 0.0 && viewport_w < 448.0 {
            t.gap + 116.0
        } else {
            t.gap
        };
        Some(named_div(
            "sketch:bar",
            div()
                .absolute()
                .top(px(top_offset))
                .left(px(t.gap))
                .w(px(316.))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(3.))
                .p(px(6.))
                .rounded(px(t.radius_card))
                .bg(t.card)
                .border_1()
                .border_color(t.card_border)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(row1)
                .child(row2)
                .child(row3)
                .child(row3b)
                .child(row4)
                .child(row5)
                .child(row6),
        ))
    }

    pub(super) fn sketch_canvas_overlays(
        &self,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> Vec<gpui_kit::AnyElement> {
        let Some(sketch) = self.sketch.as_ref() else {
            return Vec::new();
        };
        let (width, height) = self.painted.get();
        let unit = self.session.unit().as_str();
        let camera = *self.session.view().camera();
        let viewport = Viewport::new(width.max(1.0), height.max(1.0));
        let mut out = Vec::new();

        if let Some((dim_text, anchor_2d)) = sketch.canvas_dimension(unit) {
            let world = sketch.lift(anchor_2d);
            if let Some(proj) = camera.project(world, viewport) {
                let left = (proj.screen.x + 12.0).clamp(12.0, (width - 140.0).max(12.0));
                let top = (proj.screen.y - 26.0).clamp(12.0, (height - 34.0).max(12.0));
                out.push(
                    div()
                        .absolute()
                        .top(px(top))
                        .left(px(left))
                        .child(named(
                            "sketch:dim",
                            div()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(t.radius_chip))
                                .bg(t.card)
                                .border_1()
                                .border_color(t.card_border)
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.accent_ink)
                                .child(dim_text),
                        ))
                        .into_any_element(),
                );
            }
        }

        // On-canvas 2D constraint glyphs (`H`, `V`, `=`, `◎`, `{value:.1}`, `∥`, `⊥`, `Fix`, `T`).
        let over_constrained = sketch.solve_report.status == ConstraintStatus::OverConstrained;
        let mut placed_positions: Vec<(f32, f32)> = Vec::new();
        for (idx, constraint) in sketch.constraints.iter().enumerate() {
            let Some(anchor_2d) = constraint.anchor_point(&sketch.points, &sketch.arcs) else {
                continue;
            };
            let Some(proj) = camera.project(sketch.lift(anchor_2d), viewport) else {
                continue;
            };
            let mut sx = proj.screen.x;
            let sy = proj.screen.y - 12.0;
            for _ in 0..8 {
                if placed_positions
                    .iter()
                    .any(|&(px0, py0)| (sx - px0).abs() < 24.0 && (sy - py0).abs() < 16.0)
                {
                    sx += 26.0;
                } else {
                    break;
                }
            }
            let left = sx.clamp(8.0, (width - 48.0).max(8.0));
            let top = sy.clamp(8.0, (height - 24.0).max(8.0));
            placed_positions.push((left, top));

            let label = constraint.glyph_label();
            let editing_this = sketch.editing_constraint == Some(idx);
            let badge_fg = if over_constrained {
                t.axis_x
            } else if editing_this {
                t.accent_ink
            } else {
                t.ok
            };
            let badge_border = if over_constrained {
                t.axis_x
            } else if editing_this {
                t.accent
            } else {
                t.card_border
            };

            let cmd_params = match constraint.kind {
                ConstraintKind::Horizontal { segment } => {
                    json!({ "kind": "horizontal", "segment": segment })
                }
                ConstraintKind::Vertical { segment } => {
                    json!({ "kind": "vertical", "segment": segment })
                }
                ConstraintKind::Equal { a, b } => {
                    json!({ "kind": "equal", "segment": a, "other_segment": b })
                }
                ConstraintKind::Concentric { a, b } => match b {
                    ArcTarget::SketchArc(other) => {
                        json!({ "kind": "concentric", "segment": a, "other_segment": other })
                    }
                    ArcTarget::ProjectedCircle { index, .. } => {
                        json!({ "kind": "concentric", "segment": a, "projected_index": index })
                    }
                },
                ConstraintKind::Distance { a, b, value } => {
                    json!({ "kind": "distance", "points": [a, b], "value": value })
                }
                ConstraintKind::Parallel { a, b } => {
                    json!({ "kind": "parallel", "segment": a, "other_segment": b })
                }
                ConstraintKind::Perpendicular { a, b } => {
                    json!({ "kind": "perpendicular", "segment": a, "other_segment": b })
                }
                ConstraintKind::Fixed { vertex, x, y } => {
                    json!({ "kind": "fixed", "vertex": vertex, "x": x, "y": y })
                }
                ConstraintKind::Tangent { line, arc } => {
                    json!({ "kind": "tangent", "line": line, "arc": arc })
                }
                ConstraintKind::Radius { arc, value } => {
                    json!({ "kind": "radius", "arc": arc, "value": value })
                }
            };
            let kind_copy = constraint.kind;
            out.push(
                div()
                    .absolute()
                    .top(px(top))
                    .left(px(left))
                    .child(named_command(
                        format!("sketch:constraint:{idx}"),
                        "sketch.constrain",
                        cmd_params,
                        div()
                            .id(format!("sketch-constraint-{idx}"))
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(t.radius_chip))
                            .bg(if editing_this { t.accent_soft } else { t.card })
                            .border_1()
                            .border_color(badge_border)
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(badge_fg)
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(s) = this.sketch.as_mut() {
                                    match kind_copy {
                                        ConstraintKind::Distance { value, .. } => {
                                            s.editing_constraint = Some(idx);
                                            s.typed = format!("{value:.1}");
                                            s.typed_replace = true;
                                        }
                                        ConstraintKind::Horizontal { segment }
                                        | ConstraintKind::Vertical { segment } => {
                                            s.selected_segments = vec![segment];
                                        }
                                        ConstraintKind::Equal { a, b } => {
                                            s.selected_segments = vec![a, b];
                                        }
                                        ConstraintKind::Concentric { a, b } => match b {
                                            ArcTarget::SketchArc(other) => {
                                                s.selected_segments = vec![a, other];
                                            }
                                            ArcTarget::ProjectedCircle { .. } => {
                                                s.selected_segments = vec![a];
                                            }
                                        },
                                        ConstraintKind::Parallel { a, b }
                                        | ConstraintKind::Perpendicular { a, b } => {
                                            s.selected_segments = vec![a, b];
                                        }
                                        ConstraintKind::Fixed { .. } => {}
                                        ConstraintKind::Tangent { line, arc } => {
                                            s.selected_segments = vec![line, arc];
                                        }
                                        ConstraintKind::Radius { arc, value } => {
                                            s.selected_segments = vec![arc];
                                            s.editing_constraint = Some(idx);
                                            s.typed = format!("{value:.1}");
                                            s.typed_replace = true;
                                        }
                                    }
                                }
                                cx.notify();
                            }))
                            .child(label),
                    ))
                    .into_any_element(),
            );
        }

        if !sketch.typed.is_empty() {
            let (left, top) = if let Some(cur) = sketch.cursor
                && let Some(proj) = camera.project(sketch.lift(cur), viewport)
            {
                (
                    (proj.screen.x + 14.0).clamp(12.0, (width - 130.0).max(12.0)),
                    (proj.screen.y + 10.0).clamp(12.0, (height - 34.0).max(12.0)),
                )
            } else {
                (t.gap, t.gap + 148.0)
            };
            out.push(
                div()
                    .absolute()
                    .top(px(top))
                    .left(px(left))
                    .child(named(
                        "sketch:typed",
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .px(px(7.))
                            .py(px(3.))
                            .rounded(px(t.radius_control))
                            .bg(t.card)
                            .border_1()
                            .border_color(t.accent)
                            .text_size(px(t.text_caption))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(div().text_color(t.accent_ink).child(">"))
                            .child(div().text_color(t.ink).child(sketch.typed.clone()))
                            .child(div().text_color(t.muted).child("↵")),
                    ))
                    .into_any_element(),
            );
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_sketch_input_accepts_scalars_and_pairs_and_refuses_junk() {
        assert_eq!(
            parse_sketch_input("15").unwrap(),
            SketchInputValue::Single(15.0)
        );
        assert_eq!(
            parse_sketch_input(" -4, -2 ").unwrap(),
            SketchInputValue::Pair(-4.0, -2.0)
        );
        assert_eq!(
            parse_sketch_input("8x4").unwrap(),
            SketchInputValue::Pair(8.0, 4.0)
        );
        assert_eq!(
            parse_sketch_input("12 6.5").unwrap(),
            SketchInputValue::Pair(12.0, 6.5)
        );
        assert!(parse_sketch_input("").is_err());
        assert!(parse_sketch_input("NaN").is_err());
        assert!(parse_sketch_input("1, 2, 3").is_err());
    }

    #[test]
    fn rectangle_and_circle_profiles_extrude_exact_kernel_solids() {
        let rect = rectangle_points(
            cadio_model::Point2::new(4.0, 2.0),
            cadio_model::Point2::new(-4.0, -2.0),
        )
        .expect("ccw rect");
        assert_eq!(rect.len(), 4);
        let segs: Vec<_> = (0..4)
            .map(|i| cadio_model::Segment::Line {
                from: rect[i],
                to: rect[(i + 1) % 4],
            })
            .collect();
        let rect_profile = cadio_model::Profile::from_segments(segs);
        let rect_body = cadio_kernel::extrude_on(
            &rect_profile,
            cadio_model::Plane::xy(),
            cadio_kernel::Limit::offset(5.0),
            cadio_kernel::Limit::offset(5.0),
            cadio_model::Tolerance::default(),
        )
        .expect("rect solid");
        assert!((cadio_kernel::mass::volume(&rect_body) - 320.0).abs() < 1e-6);

        let (pts, arcs) =
            circle_profile(cadio_model::Point2::new(3.0, -2.0), 4.5).expect("circle profile");
        let segs: Vec<_> = (0..pts.len())
            .map(|i| {
                let from = pts[i];
                let to = pts[(i + 1) % pts.len()];
                let through = arcs.iter().find(|(a, _)| *a == i).unwrap().1;
                cadio_model::Segment::arc_through(from, through, to).unwrap()
            })
            .collect();
        let circ_profile = cadio_model::Profile::from_segments(segs);
        let circ_body = cadio_kernel::extrude_on(
            &circ_profile,
            cadio_model::Plane::xy(),
            cadio_kernel::Limit::offset(5.0),
            cadio_kernel::Limit::offset(5.0),
            cadio_model::Tolerance::default(),
        )
        .expect("circle solid");
        let expected = std::f64::consts::PI * 4.5 * 4.5 * 10.0;
        assert!((cadio_kernel::mass::volume(&circ_body) - expected).abs() < 1e-6);
    }

    #[test]
    fn sketch_tool_parses_wave10_tools_and_reference_snap_prioritizes_endpoints_and_midpoints() {
        assert_eq!(
            SketchTool::parse("center_rect").unwrap(),
            SketchTool::CenterRect
        );
        assert_eq!(SketchTool::parse("slot").unwrap(), SketchTool::Slot);
        assert_eq!(SketchTool::CenterRect.as_str(), "center_rect");
        assert_eq!(SketchTool::Slot.as_str(), "slot");

        let end_pt = cadio_model::Point2::new(4.0, 2.0);
        let mid_pt = cadio_model::Point2::new(2.0, 2.0);
        let (snapped_end, kind_end) = resolve_sketch_snap_with_refs(
            cadio_model::Point2::new(4.05, 1.98),
            (200.0, 200.0),
            None,
            &[],
            false,
            false,
            false,
            &[(end_pt, Some((201.0, 201.0)))],
            &[(mid_pt, Some((100.0, 200.0)))],
            0.2,
        );
        assert_eq!(snapped_end, end_pt);
        assert_eq!(kind_end, Some(SketchSnapKind::Endpoint));

        let (snapped_mid, kind_mid) = resolve_sketch_snap_with_refs(
            cadio_model::Point2::new(2.02, 2.03),
            (102.0, 198.0),
            None,
            &[],
            false,
            false,
            false,
            &[(end_pt, Some((201.0, 201.0)))],
            &[(mid_pt, Some((100.0, 200.0)))],
            0.2,
        );
        assert_eq!(snapped_mid, mid_pt);
        assert_eq!(kind_mid, Some(SketchSnapKind::Midpoint));
    }
}
