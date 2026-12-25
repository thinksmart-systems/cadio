//! Swiss / Orthographic Industrial direct viewport joint dragging.
//!
//! Renders a 3D-anchored Signal Vermilion (`theme::nsh::accent`) rotational arc or
//! bidirectional linear arrow gizmo on an active driven `Revolute` / `Slider` mate,
//! paired with a 45° technical leader line and `0px` sharp engineering readout tag.
//! Pointer drags project directly onto the joint's active DOF through the incremental
//! motion fast path and commit exactly one atomic undo step on mouse release.

use cadio_model::mate::{MateDofKind, MateKind};
use cadio_viewer::{CameraState, Point2, Vec3, Viewport};
use nsh_core::{PointerEvents, prelude::*};
use nsh_ui_sdk::{ButtonPartsConfig, use_button_parts};

use super::super::{Shared, state::Workbench};
use crate::{gpu, manipulator as m, session::CommandError};

const JOINT_RING_RADIUS_PX: f32 = 52.0;
const JOINT_ARROW_PX: f32 = 54.0;
const JOINT_HUB_PX: f32 = 3.5;
const JOINT_HIT_PX: f32 = 9.0;
const EDGE_ON_AXIS_DOT: f32 = 0.16;
const LEADER_DIAG_PX: f32 = 74.0;
const LEADER_SHOULDER_PX: f32 = 14.0;
const TAG_PAD_X_PX: f32 = 7.0;
const TAG_HEIGHT_PX: f32 = 22.0;
const TAG_MARGIN_PX: f32 = 10.0;
const ANCHOR_TICK_HALF_PX: f32 = 2.0;
const REVOLUTE_SNAP_DEG: f64 = 15.0;
const SLIDER_SNAP_UNIT: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell_nsh) enum JointKind {
    Revolute,
    Slider,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::shell_nsh) enum JointDriveTarget {
    Mate { mate_id: String },
    Parameter { name: String, mate_id: String },
}

impl JointDriveTarget {
    fn mate_id(&self) -> &str {
        match self {
            Self::Mate { mate_id } | Self::Parameter { mate_id, .. } => mate_id,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct ActiveJoint {
    pub mate_id: String,
    pub parent_entity: String,
    pub child_entity: String,
    pub kind: JointKind,
    pub origin: Vec3,
    pub axis: Vec3,
    pub value: f64,
    pub bounds: Option<(f64, f64)>,
    pub unit_label: &'static str,
    pub target: JointDriveTarget,
}

#[derive(Clone, Debug)]
pub(in crate::shell_nsh) struct JointDrag {
    pub joint: ActiveJoint,
    pub start_screen: Point2,
    pub start_axis_t: Option<f32>,
    pub start_rad: Option<f32>,
    pub prev_rad: Option<f32>,
    pub unwrapped_delta_rad: f32,
    pub start_value: f64,
    pub current_value: f64,
    pub moved: bool,
    pub edit_started: bool,
    pub dragged_from_tag: bool,
}

#[derive(Default)]
pub(in crate::shell_nsh) struct JointGizmoState {
    pub drag: Option<JointDrag>,
    pub hover: bool,
    pub inline: Option<super::tag_input::JointInlineEdit>,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct LeaderGeometry {
    pub anchor: Point2,
    pub elbow: Point2,
    pub shoulder_end: Point2,
    pub tag_pos: Point2,
    pub tag_size: [f32; 2],
    pub label: String,
    pub kind: JointKind,
}

impl LeaderGeometry {
    pub(in crate::shell_nsh) fn contains_tag(&self, screen: Point2) -> bool {
        screen.x >= self.tag_pos.x
            && screen.x <= self.tag_pos.x + self.tag_size[0]
            && screen.y >= self.tag_pos.y
            && screen.y <= self.tag_pos.y + self.tag_size[1]
    }
}

fn clean_zero_f64(v: f64) -> f64 {
    if v.abs() < 1e-4 { 0.0 } else { v }
}

/// Format the Swiss engineering tag readout (`↻ 142.0° ↔` for Revolute, `↔ 12.0 <unit>` for Slider).
pub(in crate::shell_nsh) fn tag_label(kind: JointKind, value: f64, unit_label: &str) -> String {
    let v = clean_zero_f64(value);
    match kind {
        JointKind::Revolute => format!("↻ {v:.1}° ↔"),
        JointKind::Slider => format!("↔ {v:.1} {unit_label}"),
    }
}

fn resolve_drive_target(
    session: &crate::session::Session,
    mate_id: &str,
) -> Option<JointDriveTarget> {
    use cadio_model::commands::{MATE, SET_MATE_VALUE};

    let active_cfg_overrides = session
        .active_configuration()
        .and_then(|name| session.configurations().get(name));
    let bindings = session.bindings();
    if !bindings.is_empty() {
        let params = session.parameters();
        for rec in session.program().iter().rev() {
            if !matches!(rec.command.as_str(), MATE | SET_MATE_VALUE) {
                continue;
            }
            if rec.params.get("id").and_then(serde_json::Value::as_str) != Some(mate_id) {
                continue;
            }
            for field in ["kind.angle", "kind.offset", "angle", "offset", "value"] {
                let key = format!("{}.{field}", rec.id);
                if let Some(expr) = bindings.get(&key) {
                    let ident = expr.trim();
                    if active_cfg_overrides.is_some_and(|cfg| {
                        cfg.parameters.contains_key(ident)
                            || cadio_model::referenced_identifiers(expr).is_ok_and(|ids| {
                                ids.iter().any(|id| cfg.parameters.contains_key(id))
                            })
                    }) {
                        return None;
                    }
                    if cadio_model::is_valid_identifier(ident)
                        && params
                            .get(ident)
                            .and_then(|v| v.trim().parse::<f64>().ok())
                            .is_some_and(f64::is_finite)
                    {
                        return Some(JointDriveTarget::Parameter {
                            name: ident.to_owned(),
                            mate_id: mate_id.to_owned(),
                        });
                    }
                }
            }
            break;
        }
    }
    Some(JointDriveTarget::Mate {
        mate_id: mate_id.to_owned(),
    })
}

fn from_solved_mate(
    session: &crate::session::Session,
    info: &cadio_model::mate::SolvedMateInfo,
) -> Option<ActiveJoint> {
    let (kind, origin, dir, value) = match (&info.kind, &info.dof) {
        (
            MateKind::Revolute { angle },
            MateDofKind::Revolute {
                axis_origin,
                axis_dir,
                ..
            },
        ) => (JointKind::Revolute, *axis_origin, *axis_dir, *angle),
        (
            MateKind::Slider { offset },
            MateDofKind::Slider {
                axis_origin,
                axis_dir,
                ..
            },
        ) => (JointKind::Slider, *axis_origin, *axis_dir, *offset),
        _ => return None,
    };
    if !value.is_finite() {
        return None;
    }
    let axis = Vec3::new(dir[0] as f32, dir[1] as f32, dir[2] as f32).normalize()?;
    let origin = Vec3::new(origin[0] as f32, origin[1] as f32, origin[2] as f32);
    if !origin.x.is_finite() || !origin.y.is_finite() || !origin.z.is_finite() {
        return None;
    }
    let target = resolve_drive_target(session, &info.id)?;
    let bounds = match &target {
        JointDriveTarget::Parameter { name, .. } => session
            .declared_params()
            .iter()
            .find(|p| p.name == *name)
            .and_then(|p| p.range),
        JointDriveTarget::Mate { .. } => None,
    };
    Some(ActiveJoint {
        mate_id: info.id.clone(),
        parent_entity: info.parent_entity.clone(),
        child_entity: info.child_entity.clone(),
        kind,
        origin,
        axis,
        value,
        bounds,
        unit_label: session.unit().as_str(),
        target,
    })
}

/// Resolve the active driven `Revolute` or `Slider` joint for the current workbench state.
pub(in crate::shell_nsh) fn active_joint(wb: &Workbench) -> Option<ActiveJoint> {
    if wb.sketch_open() || wb.picker || wb.drawing().is_open() || wb.previewed_task().is_some() {
        return None;
    }
    let session = wb.session();
    let solved = session.solved_mates()?;
    if let Some(drag) = wb.gizmo().joint.drag.as_ref() {
        if let Some(info) = solved.mate(drag.joint.target.mate_id())
            && let Some(mut joint) = from_solved_mate(session, info)
        {
            joint.value = drag.current_value;
            return Some(joint);
        }
        let mut fallback = drag.joint.clone();
        fallback.value = drag.current_value;
        return Some(fallback);
    }

    let picks = session.view().selection().picks();
    if !picks.is_empty()
        && picks.iter().all(|p| {
            matches!(
                p.kind,
                cadio_viewer::PickKind::Face | cadio_viewer::PickKind::Edge
            )
        })
    {
        return None;
    }

    let selected = session.selected_feature_ids();
    if selected.is_empty() {
        if !wb.focus_mode() || !wb.focus_parameters_open() {
            return None;
        }
        // In Focus mode with Parameters open and no selection, surface the primary
        // parameter-driven joint (e.g. `crank_deg` on an engine assembly).
        for info in &solved.mates {
            if let Some(joint) = from_solved_mate(session, info)
                && matches!(joint.target, JointDriveTarget::Parameter { .. })
            {
                return Some(joint);
            }
        }
        for info in &solved.mates {
            if let Some(joint) = from_solved_mate(session, info) {
                return Some(joint);
            }
        }
        return None;
    }
    // Prefer a driven joint whose child occurrence is selected.
    for info in &solved.mates {
        if selected.iter().any(|id| id == &info.child_entity)
            && let Some(joint) = from_solved_mate(session, info)
        {
            return Some(joint);
        }
    }
    // Only fall back to parent_entity when Parameters is open or outside Focus mode,
    // so selecting a static housing body in Focus mode keeps its 3D Move triad unobstructed.
    if !wb.focus_mode() || wb.focus_parameters_open() {
        for info in &solved.mates {
            if selected.iter().any(|id| id == &info.parent_entity)
                && let Some(joint) = from_solved_mate(session, info)
            {
                return Some(joint);
            }
        }
    }
    None
}

/// Emit 3D GPU gizmo primitives for the active driven joint in Signal Vermilion (`tokens.accent`).
pub(in crate::shell_nsh) fn primitives(wb: &Workbench) -> Vec<gpu::GizmoPrimitive> {
    let Some(joint) = active_joint(wb) else {
        return Vec::new();
    };
    let view = wb.session().view();
    let cam = view.camera();
    let vp = view.viewport();
    let Some(wpp) = m::world_per_px_at(cam, vp, joint.origin) else {
        return Vec::new();
    };
    let tokens = crate::theme::tokens(wb.dark);
    let drag = wb.gizmo().joint.drag.as_ref();
    let active = drag.is_some();
    let hovered = wb.gizmo().joint.hover;
    let accent = if active || hovered {
        m::lift_color(tokens.accent, tokens.on_accent, 0.22)
    } else {
        tokens.accent
    };
    let colour = gpu::linear(accent.r, accent.g, accent.b, 1.0);
    let center = [joint.origin.x, joint.origin.y, joint.origin.z];
    let axis = [joint.axis.x, joint.axis.y, joint.axis.z];
    let hub_radius = (if active || hovered {
        JOINT_HUB_PX * 1.25
    } else {
        JOINT_HUB_PX
    }) * wpp;

    let mut out = vec![gpu::GizmoPrimitive {
        kind: gpu::GizmoMeshKind::Hub {
            center,
            radius: hub_radius,
        },
        colour,
        active,
        hovered,
    }];

    match joint.kind {
        JointKind::Revolute => {
            let view_dir = cam
                .view_from(joint.origin)
                .normalize()
                .unwrap_or(cam.basis().0 * -1.0);
            if view_dir.dot(joint.axis).abs() < EDGE_ON_AXIS_DOT {
                // Edge-on view of the revolute plane: render a clean bidirectional tangent handle
                // perpendicular to both camera view and joint axis instead of a collapsed 1D spike.
                let tangent = joint
                    .axis
                    .cross(view_dir)
                    .normalize()
                    .unwrap_or_else(|| cam.basis().1);
                let shaft_radius = (if active || hovered { 2.4 } else { 1.9 }) * wpp;
                let head_radius = (if active || hovered { 6.0 } else { 5.2 }) * wpp;
                let head_length = 13.0 * wpp;
                let length = (JOINT_RING_RADIUS_PX * 0.72) * wpp;
                for sign in [1.0_f32, -1.0_f32] {
                    out.push(gpu::GizmoPrimitive {
                        kind: gpu::GizmoMeshKind::Arrow {
                            origin: center,
                            axis: [tangent.x * sign, tangent.y * sign, tangent.z * sign],
                            length,
                            shaft_radius,
                            head_length,
                            head_radius,
                            anchor_radius: 0.0,
                        },
                        colour,
                        active,
                        hovered,
                    });
                }
            } else {
                let sweep = drag.and_then(|d| {
                    let start_rad = d.start_rad?;
                    let delta_rad = ((d.current_value - d.start_value) as f32).to_radians();
                    Some((start_rad, delta_rad))
                });
                out.push(gpu::GizmoPrimitive {
                    kind: gpu::GizmoMeshKind::Ring {
                        center,
                        axis,
                        major_radius: JOINT_RING_RADIUS_PX * wpp,
                        tube_radius: (if active || hovered { 2.6 } else { 1.6 }) * wpp,
                        sweep,
                    },
                    colour,
                    active,
                    hovered,
                });
            }
        }
        JointKind::Slider => {
            let shaft_radius = (if active || hovered { 2.8 } else { 2.0 }) * wpp;
            let head_radius = (if active || hovered { 7.0 } else { 5.6 }) * wpp;
            let head_length = 14.0 * wpp;
            let length = JOINT_ARROW_PX * wpp;
            for sign in [1.0_f32, -1.0_f32] {
                out.push(gpu::GizmoPrimitive {
                    kind: gpu::GizmoMeshKind::Arrow {
                        origin: center,
                        axis: [axis[0] * sign, axis[1] * sign, axis[2] * sign],
                        length,
                        shaft_radius,
                        head_length,
                        head_radius,
                        anchor_radius: 0.0,
                    },
                    colour,
                    active,
                    hovered,
                });
            }
        }
    }
    out
}

/// Software fallback canvas painter for the 3D joint gizmo when GPU rendering is unavailable.
pub(in crate::shell_nsh) fn paint_software(mut p: Painter, wb: &Workbench) -> Painter {
    let Some(joint) = active_joint(wb) else {
        return p;
    };
    let view = wb.session().view();
    let cam = view.camera();
    let vp = view.viewport();
    let Some(wpp) = m::world_per_px_at(cam, vp, joint.origin) else {
        return p;
    };
    let t = crate::theme::tokens(wb.dark);
    let accent = color!(t, accent);
    let active = wb.gizmo().joint.drag.is_some();
    let hovered = wb.gizmo().joint.hover;
    let line_width = if active || hovered { 3.0 } else { 2.0 };

    match joint.kind {
        JointKind::Revolute => {
            let (u, v) = m::ring_basis(joint.axis);
            let radius = JOINT_RING_RADIUS_PX * wpp;
            p = p.begin_path().stroke_color(accent).line_width(line_width);
            let mut first = true;
            for i in 0..=64 {
                let a = std::f32::consts::TAU * i as f32 / 64.0;
                let world = joint.origin + (u * a.cos() + v * a.sin()) * radius;
                if let Some(proj) = cam.project(world, vp) {
                    p = if first {
                        p.move_to(proj.screen.x, proj.screen.y)
                    } else {
                        p.line_to(proj.screen.x, proj.screen.y)
                    };
                    first = false;
                } else {
                    first = true;
                }
            }
            p = p.stroke();
        }
        JointKind::Slider => {
            let len = JOINT_ARROW_PX * wpp;
            if let (Some(a), Some(b)) = (
                cam.project(joint.origin - joint.axis * len, vp),
                cam.project(joint.origin + joint.axis * len, vp),
            ) {
                p = p
                    .begin_path()
                    .stroke_color(accent)
                    .line_width(line_width)
                    .move_to(a.screen.x, a.screen.y)
                    .line_to(b.screen.x, b.screen.y)
                    .stroke();
            }
        }
    }
    p
}

/// Compute the 45° technical leader line and `0px` engineering tag layout in viewport coordinates.
pub(in crate::shell_nsh) fn leader_geometry(
    joint: &ActiveJoint,
    cam: &CameraState,
    vp: Viewport,
    text_ui: f32,
) -> Option<LeaderGeometry> {
    if !m::viewport_usable(vp) {
        return None;
    }
    let wpp = m::world_per_px_at(cam, vp, joint.origin)?;
    let center = cam.project(joint.origin, vp)?.screen;
    if !center.x.is_finite() || !center.y.is_finite() {
        return None;
    }

    let label = tag_label(joint.kind, joint.value, joint.unit_label);
    let tag_w = (label.chars().count() as f32 * text_ui * 0.64 + TAG_PAD_X_PX * 2.0).ceil();
    let tag_h = TAG_HEIGHT_PX;

    // Pick outward quadrant from the projected joint center so the 45° leader extends away
    // from the model and never crosses back over the ring at any camera orbit angle.
    let go_right = center.x
        + JOINT_RING_RADIUS_PX
        + LEADER_DIAG_PX
        + LEADER_SHOULDER_PX
        + tag_w
        + TAG_MARGIN_PX
        <= vp.width
        || center.x < vp.width * 0.5;
    let go_up = center.y - JOINT_RING_RADIUS_PX - LEADER_DIAG_PX - tag_h * 0.5 >= TAG_MARGIN_PX
        || center.y >= vp.height * 0.5;

    let sx = if go_right { 1.0_f32 } else { -1.0_f32 };
    let sy = if go_up { -1.0_f32 } else { 1.0_f32 };

    let anchor = match joint.kind {
        JointKind::Revolute => {
            let view_dir = cam
                .view_from(joint.origin)
                .normalize()
                .unwrap_or(cam.basis().0 * -1.0);
            let mut best: Option<(f32, Point2)> = None;
            if view_dir.dot(joint.axis).abs() < EDGE_ON_AXIS_DOT {
                let tangent = joint
                    .axis
                    .cross(view_dir)
                    .normalize()
                    .unwrap_or_else(|| cam.basis().1);
                let len = (JOINT_RING_RADIUS_PX * 0.72) * wpp;
                for sign in [-1.0_f32, 1.0_f32] {
                    if let Some(proj) = cam.project(joint.origin + tangent * (len * sign), vp) {
                        let p = proj.screen;
                        let score = (p.x - center.x) * sx + (p.y - center.y) * sy;
                        if best.is_none_or(|(b, _)| score > b) {
                            best = Some((score, p));
                        }
                    }
                }
            } else {
                let (u, v) = m::ring_basis(joint.axis);
                let radius = JOINT_RING_RADIUS_PX * wpp;
                for i in 0..32 {
                    let a = std::f32::consts::TAU * i as f32 / 32.0;
                    let world = joint.origin + (u * a.cos() + v * a.sin()) * radius;
                    if let Some(proj) = cam.project(world, vp) {
                        let p = proj.screen;
                        let score = (p.x - center.x) * sx + (p.y - center.y) * sy;
                        if best.is_none_or(|(b, _)| score > b) {
                            best = Some((score, p));
                        }
                    }
                }
            }
            best.map_or(center, |(_, p)| p)
        }
        JointKind::Slider => {
            let len = JOINT_ARROW_PX * wpp;
            let p_pos = cam
                .project(joint.origin + joint.axis * len, vp)
                .map(|p| p.screen);
            let p_neg = cam
                .project(joint.origin - joint.axis * len, vp)
                .map(|p| p.screen);
            match (p_pos, p_neg) {
                (Some(a), Some(b)) => {
                    let sa = (a.x - center.x) * sx + (a.y - center.y) * sy;
                    let sb = (b.x - center.x) * sx + (b.y - center.y) * sy;
                    if sa >= sb { a } else { b }
                }
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => center,
            }
        }
    };
    if !anchor.x.is_finite() || !anchor.y.is_finite() {
        return None;
    }

    let elbow = Point2::new(
        (anchor.x + sx * LEADER_DIAG_PX)
            .clamp(TAG_MARGIN_PX, (vp.width - TAG_MARGIN_PX).max(TAG_MARGIN_PX)),
        (anchor.y + sy * LEADER_DIAG_PX).clamp(
            TAG_MARGIN_PX + tag_h * 0.5,
            (vp.height - TAG_MARGIN_PX - tag_h * 0.5).max(TAG_MARGIN_PX + tag_h * 0.5),
        ),
    );
    let shoulder_end = Point2::new(
        (elbow.x + sx * LEADER_SHOULDER_PX)
            .clamp(TAG_MARGIN_PX, (vp.width - TAG_MARGIN_PX).max(TAG_MARGIN_PX)),
        elbow.y,
    );
    let raw_tag_x = if go_right {
        shoulder_end.x
    } else {
        shoulder_end.x - tag_w
    };
    let max_tag_x = (vp.width - tag_w - TAG_MARGIN_PX).max(TAG_MARGIN_PX);
    let max_tag_y = (vp.height - tag_h - TAG_MARGIN_PX).max(TAG_MARGIN_PX);
    let tag_pos = Point2::new(
        raw_tag_x.clamp(TAG_MARGIN_PX, max_tag_x),
        (shoulder_end.y - tag_h * 0.5).clamp(TAG_MARGIN_PX, max_tag_y),
    );

    Some(LeaderGeometry {
        anchor,
        elbow,
        shoulder_end,
        tag_pos,
        tag_size: [tag_w, tag_h],
        label,
        kind: joint.kind,
    })
}

/// Paint the crisp 1px hairline 45° technical leader line and anchor tick in Signal Vermilion.
pub(in crate::shell_nsh) fn paint_leader(
    p: Painter,
    leader: &LeaderGeometry,
    is_dark: bool,
) -> Painter {
    let t = crate::theme::tokens(is_dark);
    let accent = color!(t, accent);
    let hairline = ely_nsh_base::tokens::stroke::HAIRLINE.0;
    let a = leader.anchor;
    let e = leader.elbow;
    let s = leader.shoulder_end;
    let r = ANCHOR_TICK_HALF_PX;
    p.begin_path()
        .stroke_color(accent)
        .line_width(hairline)
        .move_to(a.x, a.y)
        .line_to(e.x, e.y)
        .line_to(s.x, s.y)
        .stroke()
        .begin_path()
        .fill_color(accent)
        .move_to(a.x - r, a.y - r)
        .line_to(a.x + r, a.y - r)
        .line_to(a.x + r, a.y + r)
        .line_to(a.x - r, a.y + r)
        .close_path()
        .fill()
}

/// Render the `0px` sharp solid Signal Vermilion engineering readout tag (`↻ 142.0° ↔` / `↔ 12.0 mm`).
pub(in crate::shell_nsh) fn tag_overlay(
    state: Shared,
    changed: Signal<u64>,
    camera_rev: Signal<u64>,
    bounds: Signal<[f32; 2]>,
) -> impl IntoElement {
    let layout_state = state.clone();
    let layout = computed(move || {
        changed.get();
        camera_rev.get();
        let size = bounds.get();
        let wb = layout_state.borrow();
        let joint = active_joint(&wb)?;
        let vp = if size[0] > 0.0 && size[1] > 0.0 {
            Viewport::new(size[0], size[1])
        } else {
            wb.session().view().viewport()
        };
        let t = crate::theme::tokens(wb.dark);
        let geom = leader_geometry(&joint, wb.session().view().camera(), vp, t.text_ui)?;
        let inline = wb.gizmo().joint.inline.clone();
        Some((geom, t.text_ui, inline))
    });

    dynamic(move || {
        let Some((geom, text_ui, inline)) = layout.get() else {
            return view().pointer_events(PointerEvents::None);
        };
        if let Some(edit) = inline {
            let (min, max) = edit.joint.bounds.unwrap_or(match edit.joint.kind {
                JointKind::Revolute => (-3600.0, 3600.0),
                JointKind::Slider => (-500.0, 500.0),
            });
            let step = match edit.joint.kind {
                JointKind::Revolute => 1.0,
                JointKind::Slider => 0.5,
            };
            let saved_change = stored(state.clone());
            let saved_commit = stored(state.clone());
            return super::tag_input::inline_tag_input(
                super::tag_input::TagInputSpec {
                    sdk_id: "cadio.joint:leader_tag".into(),
                    label: "Joint value".into(),
                    test_id: "joint:inline_input",
                    pos: geom.tag_pos,
                    width: geom.tag_size[0],
                    height: geom.tag_size[1],
                    text_size: text_ui,
                    initial_value: edit.joint.value,
                    initial_text: edit.text,
                    min,
                    max,
                    step,
                },
                move |raw| saved_change.with(|s| s.borrow_mut().type_joint_inline(raw)),
                move |val| {
                    let res = saved_commit.with(|s| s.borrow_mut().commit_joint_inline(val));
                    changed.update(|n| *n = n.wrapping_add(1));
                    res.map_err(|e| e.to_string())
                },
            );
        }
        let open_state = stored(state.clone());
        let label = geom.label;
        let open_parts = use_button_parts(ButtonPartsConfig::new(
            "cadio.joint:leader_tag_open",
            format!("Edit joint value ({label})"),
            move || {
                let opened = open_state.with(|s| {
                    let mut wb = s.borrow_mut();
                    let target = active_joint(&wb)?;
                    Some(wb.open_joint_inline(target))
                });
                if opened == Some(true) {
                    changed.update(|n| *n = n.wrapping_add(1));
                    Ok(())
                } else {
                    Err("no active joint".into())
                }
            },
        ));
        open_parts
            .bind_trigger_with_presence(
                view()
                    .test_id("joint:leader_tag")
                    .absolute()
                    .left(px(geom.tag_pos.x))
                    .top(px(geom.tag_pos.y))
                    .w(px(geom.tag_size[0]))
                    .h(px(geom.tag_size[1]))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(TAG_PAD_X_PX))
                    .rounded(ely_nsh_base::tokens::radius::NONE)
                    .border(ely_nsh_base::tokens::stroke::HAIRLINE)
                    .border_color(crate::theme::nsh::accent)
                    .bg(crate::theme::nsh::accent)
                    .child(
                        text(label)
                            .font_family("monospace")
                            .text_size(px(text_ui))
                            .text_color(crate::theme::nsh::accent_foreground),
                    ),
            )
            .pointer_events(PointerEvents::None)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HitRegion {
    Gizmo,
    Tag,
}

fn hit_region(wb: &Workbench, screen: Point2) -> Option<HitRegion> {
    let joint = active_joint(wb)?;
    let view = wb.session().view();
    let cam = view.camera();
    let vp = view.viewport();
    let t = crate::theme::tokens(wb.dark);
    if let Some(leader) = leader_geometry(&joint, cam, vp, t.text_ui)
        && leader.contains_tag(screen)
    {
        return Some(HitRegion::Tag);
    }
    let wpp = m::world_per_px_at(cam, vp, joint.origin)?;
    match joint.kind {
        JointKind::Revolute => {
            let (u, v) = m::ring_basis(joint.axis);
            let radius = JOINT_RING_RADIUS_PX * wpp;
            let mut prev = None;
            let mut min_dist = f32::INFINITY;
            for i in 0..=64 {
                let a = std::f32::consts::TAU * i as f32 / 64.0;
                let cur = cam
                    .project(joint.origin + (u * a.cos() + v * a.sin()) * radius, vp)
                    .map(|p| p.screen);
                if let (Some(p0), Some(p1)) = (prev, cur) {
                    let (d, _) = m::dist_point_to_seg_2d(screen, p0, p1);
                    if d < min_dist {
                        min_dist = d;
                    }
                }
                prev = cur;
            }
            (min_dist <= JOINT_HIT_PX).then_some(HitRegion::Gizmo)
        }
        JointKind::Slider => {
            let len = JOINT_ARROW_PX * wpp;
            let p0 = cam.project(joint.origin - joint.axis * len, vp)?.screen;
            let p1 = cam.project(joint.origin + joint.axis * len, vp)?.screen;
            let (d, _) = m::dist_point_to_seg_2d(screen, p0, p1);
            (d <= JOINT_HIT_PX).then_some(HitRegion::Gizmo)
        }
    }
}

/// Project pointer motion onto the dragged joint's active DOF.
pub(in crate::shell_nsh) fn project_drag_value(
    drag: &mut JointDrag,
    cam: &CameraState,
    vp: Viewport,
    screen: Point2,
    coarse: bool,
) -> Option<f64> {
    if !drag.moved
        && (screen.x - drag.start_screen.x).hypot(screen.y - drag.start_screen.y)
            >= m::CLICK_TRAVEL_PX
    {
        drag.moved = true;
    }
    if !drag.moved {
        return None;
    }

    let raw = match drag.joint.kind {
        JointKind::Revolute => {
            if !drag.dragged_from_tag
                && let (Some(prev), Some(now)) = (
                    drag.prev_rad,
                    m::ring_plane_angle(cam, vp, drag.joint.origin, drag.joint.axis, screen),
                )
            {
                let step = m::wrap_pi(now - prev);
                drag.unwrapped_delta_rad += step;
                drag.prev_rad = Some(now);
                drag.start_value + f64::from(drag.unwrapped_delta_rad.to_degrees())
            } else {
                // Edge-on camera or direct tag scrub: project along the rendered tangent arrow
                // when dragging the handle, or horizontal screen drag when scrubbing the tag.
                let dx = screen.x - drag.start_screen.x;
                let dy = screen.y - drag.start_screen.y;
                let along_px = if !drag.dragged_from_tag
                    && let Some(wpp) = m::world_per_px_at(cam, vp, drag.joint.origin)
                {
                    let view_dir = cam
                        .view_from(drag.joint.origin)
                        .normalize()
                        .unwrap_or(cam.basis().0 * -1.0);
                    let tangent = drag
                        .joint
                        .axis
                        .cross(view_dir)
                        .normalize()
                        .unwrap_or_else(|| cam.basis().1);
                    let len = (JOINT_RING_RADIUS_PX * 0.72) * wpp;
                    if let (Some(p0), Some(p1)) = (
                        cam.project(drag.joint.origin, vp),
                        cam.project(drag.joint.origin + tangent * len, vp),
                    ) {
                        let tx = p1.screen.x - p0.screen.x;
                        let ty = p1.screen.y - p0.screen.y;
                        let tlen = tx.hypot(ty);
                        if tlen > 1e-3 {
                            (dx * tx + dy * ty) / tlen
                        } else {
                            dx
                        }
                    } else {
                        dx
                    }
                } else {
                    dx
                };
                drag.start_value + f64::from(along_px) * 0.5
            }
        }
        JointKind::Slider => {
            if !drag.dragged_from_tag
                && let Some(start_t) = drag.start_axis_t
            {
                let cur_t = m::axis_param_under_screen(
                    cam,
                    vp,
                    drag.joint.origin,
                    drag.joint.axis,
                    screen,
                )?;
                drag.start_value + f64::from(cur_t - start_t)
            } else {
                let wpp = m::world_per_px_at(cam, vp, drag.joint.origin)?;
                let (dx, dy) = (
                    screen.x - drag.start_screen.x,
                    screen.y - drag.start_screen.y,
                );
                let screen_delta = if let (Some(p0), Some(p1)) = (
                    cam.project(drag.joint.origin, vp),
                    cam.project(
                        drag.joint.origin + drag.joint.axis * (JOINT_ARROW_PX * wpp),
                        vp,
                    ),
                ) {
                    let ax = p1.screen.x - p0.screen.x;
                    let ay = p1.screen.y - p0.screen.y;
                    let len = ax.hypot(ay);
                    if len > 1e-3 && !drag.dragged_from_tag {
                        (dx * ax + dy * ay) / len
                    } else {
                        dx
                    }
                } else {
                    dx
                };
                drag.start_value + f64::from(screen_delta * wpp)
            }
        }
    };

    if !raw.is_finite() {
        return None;
    }
    let bounded = match drag.joint.bounds {
        Some((min, max))
            if drag.joint.kind == JointKind::Revolute && (max - min - 360.0).abs() < 1e-3 =>
        {
            min + (raw - min).rem_euclid(360.0)
        }
        Some((min, max)) => raw.clamp(min, max),
        None => raw,
    };

    let snapped = if coarse {
        let step = match drag.joint.kind {
            JointKind::Revolute => REVOLUTE_SNAP_DEG,
            JointKind::Slider => SLIDER_SNAP_UNIT,
        };
        (bounded / step).round() * step
    } else {
        (bounded * 10.0).round() / 10.0
    };
    let final_val = match drag.joint.bounds {
        Some((min, max)) => snapped.clamp(min, max),
        None => snapped,
    };
    Some(clean_zero_f64(final_val))
}

pub(super) fn apply_motion_value(
    wb: &mut Workbench,
    target: &JointDriveTarget,
    value: f64,
) -> Result<(), CommandError> {
    let applied_fast = match target {
        JointDriveTarget::Parameter { name, .. } => wb
            .session_mut()
            .try_set_motion_parameter(name, value)
            .map_err(CommandError::Refused)?,
        JointDriveTarget::Mate { mate_id } => wb
            .session_mut()
            .try_set_motion_mate_value(mate_id, value)
            .map_err(CommandError::Refused)?,
    };
    if !applied_fast {
        match target {
            JointDriveTarget::Parameter { name, .. } => {
                wb.call(
                    "doc.set_parameter",
                    serde_json::json!({ "name": name, "expr": format!("{value:.4}") }),
                )?;
            }
            JointDriveTarget::Mate { mate_id } => {
                wb.call(
                    cadio_model::commands::SET_MATE_VALUE,
                    serde_json::json!({ "id": mate_id, "value": value }),
                )?;
            }
        }
    }
    Ok(())
}

impl Workbench {
    pub(in crate::shell_nsh) fn joint_drag_active(&self) -> bool {
        self.gizmo().joint.drag.is_some()
    }

    pub(in crate::shell_nsh) fn update_joint_hover(&mut self, point: [f32; 2]) -> bool {
        let next = hit_region(self, Point2::new(point[0], point[1])).is_some();
        let prev = self.gizmo().joint.hover;
        if prev != next {
            self.gizmo_mut().joint.hover = next;
            true
        } else {
            false
        }
    }

    pub(in crate::shell_nsh) fn clear_joint_hover(&mut self) -> bool {
        if self.gizmo().joint.hover {
            self.gizmo_mut().joint.hover = false;
            true
        } else {
            false
        }
    }

    pub(in crate::shell_nsh) fn begin_joint_drag_at(&mut self, point: [f32; 2]) -> bool {
        let screen = Point2::new(point[0], point[1]);
        let Some(region) = hit_region(self, screen) else {
            return false;
        };
        let Some(joint) = active_joint(self) else {
            return false;
        };
        let view = self.session().view();
        let cam = *view.camera();
        let vp = view.viewport();
        let start_rad = if joint.kind == JointKind::Revolute {
            m::ring_plane_angle(&cam, vp, joint.origin, joint.axis, screen)
        } else {
            None
        };
        let start_axis_t = if joint.kind == JointKind::Slider
            && !m::axis_is_grazing(&cam, joint.origin, joint.axis)
        {
            m::axis_param_under_screen(&cam, vp, joint.origin, joint.axis, screen)
        } else {
            None
        };
        let start_value = joint.value;
        self.gizmo_mut().joint.drag = Some(JointDrag {
            joint,
            start_screen: screen,
            start_axis_t,
            start_rad,
            prev_rad: start_rad,
            unwrapped_delta_rad: 0.0,
            start_value,
            current_value: start_value,
            moved: false,
            edit_started: false,
            dragged_from_tag: region == HitRegion::Tag,
        });
        true
    }

    pub(in crate::shell_nsh) fn move_joint_drag(
        &mut self,
        point: [f32; 2],
        coarse: bool,
    ) -> Result<(), CommandError> {
        let screen = Point2::new(point[0], point[1]);
        let view = self.session().view();
        let cam = *view.camera();
        let vp = view.viewport();

        let (target, next_value, need_edit_start) = {
            let Some(drag) = self.gizmo_mut().joint.drag.as_mut() else {
                return Ok(());
            };
            let Some(next) = project_drag_value(drag, &cam, vp, screen, coarse) else {
                return Ok(());
            };
            if (next - drag.current_value).abs() < 1e-6 {
                return Ok(());
            }
            (drag.joint.target.clone(), next, !drag.edit_started)
        };

        if need_edit_start {
            self.session_mut().begin_edit();
            self.session_mut().capture_motion_drag_checkpoint();
            if let Some(drag) = self.gizmo_mut().joint.drag.as_mut() {
                drag.edit_started = true;
            }
        }

        apply_motion_value(self, &target, next_value)?;
        if let Some(drag) = self.gizmo_mut().joint.drag.as_mut() {
            drag.current_value = next_value;
        }
        Ok(())
    }

    pub(in crate::shell_nsh) fn end_joint_drag(&mut self) -> Result<(), CommandError> {
        let Some(drag) = self.gizmo_mut().joint.drag.take() else {
            return Ok(());
        };
        if drag.edit_started {
            let param_name = match &drag.joint.target {
                JointDriveTarget::Parameter { name, .. } => Some(name.as_str()),
                JointDriveTarget::Mate { .. } => None,
            };
            self.session_mut()
                .sync_motion_param_to_authored_source(param_name, drag.current_value);
            self.session_mut().end_edit();
            self.finish_fast_motion_edit(true);
        } else if drag.dragged_from_tag && !drag.moved {
            self.open_joint_inline(drag.joint);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "joint_gizmo_tests.rs"]
mod tests;
