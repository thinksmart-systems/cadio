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

use super::super::{Shared, state::Workbench};
use crate::{gpu, manipulator as m, session::CommandError};

const JOINT_RING_RADIUS_PX: f32 = 62.0;
const JOINT_ARROW_PX: f32 = 58.0;
const JOINT_HUB_PX: f32 = 4.5;
const JOINT_HIT_PX: f32 = 12.0;
const LEADER_DIAG_PX: f32 = 36.0;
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
    Some(ActiveJoint {
        mate_id: info.id.clone(),
        parent_entity: info.parent_entity.clone(),
        child_entity: info.child_entity.clone(),
        kind,
        origin,
        axis,
        value,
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

    let selected = session.selected_feature_ids();
    if selected.is_empty() {
        return None;
    }
    // Prefer a driven joint whose child occurrence is selected, then fall back to parent.
    for info in &solved.mates {
        if selected.iter().any(|id| id == &info.child_entity)
            && let Some(joint) = from_solved_mate(session, info)
        {
            return Some(joint);
        }
    }
    for info in &solved.mates {
        if selected.iter().any(|id| id == &info.parent_entity)
            && let Some(joint) = from_solved_mate(session, info)
        {
            return Some(joint);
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
    let accent = crate::theme::tokens(wb.dark).accent;
    let colour = gpu::linear(accent.r, accent.g, accent.b, 1.0);
    let drag = wb.gizmo().joint.drag.as_ref();
    let active = drag.is_some();
    let hovered = wb.gizmo().joint.hover;
    let center = [joint.origin.x, joint.origin.y, joint.origin.z];
    let axis = [joint.axis.x, joint.axis.y, joint.axis.z];

    let mut out = vec![gpu::GizmoPrimitive {
        kind: gpu::GizmoMeshKind::Hub {
            center,
            radius: JOINT_HUB_PX * wpp,
        },
        colour,
        active,
        hovered,
    }];

    match joint.kind {
        JointKind::Revolute => {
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
                    tube_radius: (if active || hovered { 3.0 } else { 2.2 }) * wpp,
                    sweep,
                },
                colour,
                active,
                hovered,
            });
        }
        JointKind::Slider => {
            let shaft_radius = (if active || hovered { 2.5 } else { 2.0 }) * wpp;
            let head_radius = (if active || hovered { 6.4 } else { 5.6 }) * wpp;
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
    let anchor_world = match joint.kind {
        JointKind::Revolute => {
            let perim = m::ring_perimeter_dir(cam, joint.origin, joint.axis);
            joint.origin + perim * (JOINT_RING_RADIUS_PX * wpp)
        }
        JointKind::Slider => joint.origin + joint.axis * (JOINT_ARROW_PX * wpp),
    };
    let anchor = cam
        .project(anchor_world, vp)
        .or_else(|| cam.project(joint.origin, vp))?
        .screen;
    if !anchor.x.is_finite() || !anchor.y.is_finite() {
        return None;
    }

    let label = tag_label(joint.kind, joint.value, joint.unit_label);
    let tag_w = (label.chars().count() as f32 * text_ui * 0.64 + TAG_PAD_X_PX * 2.0).ceil();
    let tag_h = TAG_HEIGHT_PX;

    let go_right = anchor.x + LEADER_DIAG_PX + LEADER_SHOULDER_PX + tag_w + TAG_MARGIN_PX
        <= vp.width
        || anchor.x < vp.width * 0.5;
    let go_up = anchor.y - LEADER_DIAG_PX - tag_h * 0.5 >= TAG_MARGIN_PX;

    let sx = if go_right { 1.0 } else { -1.0 };
    let sy = if go_up { -1.0 } else { 1.0 };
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
    let layout = computed(move || {
        changed.get();
        camera_rev.get();
        let size = bounds.get();
        let wb = state.borrow();
        let joint = active_joint(&wb)?;
        let vp = if size[0] > 0.0 && size[1] > 0.0 {
            Viewport::new(size[0], size[1])
        } else {
            wb.session().view().viewport()
        };
        let t = crate::theme::tokens(wb.dark);
        let geom = leader_geometry(&joint, wb.session().view().camera(), vp, t.text_ui)?;
        Some((geom, t.text_ui))
    });

    dynamic(move || {
        let Some((geom, text_ui)) = layout.get() else {
            return view().pointer_events(PointerEvents::None);
        };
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
            .pointer_events(PointerEvents::None)
            .child(
                text(geom.label)
                    .font_family("monospace")
                    .text_size(px(text_ui))
                    .text_color(crate::theme::nsh::accent_foreground),
            )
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
                // Edge-on camera or direct tag scrub: horizontal screen drag maps smoothly to degrees.
                let dx = f64::from(screen.x - drag.start_screen.x);
                drag.start_value + dx * 0.5
            }
        }
        JointKind::Slider => {
            if !drag.dragged_from_tag
                && let (Some(start_t), Some(cur_t)) = (
                    drag.start_axis_t,
                    m::axis_param_under_screen(cam, vp, drag.joint.origin, drag.joint.axis, screen),
                )
            {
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

    let snapped = if coarse {
        let step = match drag.joint.kind {
            JointKind::Revolute => REVOLUTE_SNAP_DEG,
            JointKind::Slider => SLIDER_SNAP_UNIT,
        };
        (raw / step).round() * step
    } else {
        (raw * 10.0).round() / 10.0
    };
    Some(clean_zero_f64(snapped))
}

fn apply_motion_value(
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
        let start_axis_t = if joint.kind == JointKind::Slider {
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
            self.session_mut().end_edit();
            self.finish_fast_motion_edit(true);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn setup_viewport(wb: &mut Workbench) {
        wb.resize_viewport(900.0, 640.0);
        let cam = wb.session_mut().view_mut().camera_mut();
        *cam = CameraState::new(Vec3::new(4.0, 2.0, 0.0), 40.0);
        cam.set_named_view(cadio_viewer::NamedView::Iso);
    }

    fn create_four_bar_workbench() -> (Workbench, String, String, String, String) {
        let mut wb = Workbench::new();
        setup_viewport(&mut wb);
        let def = wb
            .call(
                "doc.create_body",
                json!({"width": 4.0, "height": 1.0, "above": 1.0, "below": 1.0}),
            )
            .expect("create_body")
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();

        let ground = wb
            .call(
                "doc.occurrence",
                json!({"definition": def, "x": 0.0, "y": 0.0, "z": 0.0}),
            )
            .expect("ground")
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let crank = wb
            .call(
                "doc.occurrence",
                json!({"definition": def, "x": 0.0, "y": 0.0, "z": 0.0, "spin": 60.0}),
            )
            .expect("crank")
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let coupler = wb
            .call(
                "doc.occurrence",
                json!({"definition": def, "x": 1.0, "y": 1.732, "z": 0.0, "spin": 15.0}),
            )
            .expect("coupler")
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let rocker = wb
            .call(
                "doc.occurrence",
                json!({"definition": def, "x": 4.0, "y": 0.0, "z": 0.0, "spin": 85.0}),
            )
            .expect("rocker")
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();

        let a = |entity: &str, origin: [f64; 3]| {
            json!({
                "entity": entity,
                "origin": origin,
                "normal": [0.0, 0.0, 1.0],
                "ref_axis": [1.0, 0.0, 0.0],
                "label": ""
            })
        };

        wb.call(
            cadio_model::commands::MATE,
            json!({
                "id": "crank_drive",
                "parent": a(&ground, [0.0, 0.0, 0.0]),
                "child": a(&crank, [0.0, 0.0, 0.0]),
                "kind": { "kind": "revolute", "angle": 60.0 }
            }),
        )
        .expect("crank_drive");
        wb.call(
            cadio_model::commands::MATE,
            json!({
                "id": "pin_b",
                "parent": a(&crank, [2.0, 0.0, 0.0]),
                "child": a(&coupler, [0.0, 0.0, 0.0]),
                "kind": { "kind": "coincident" }
            }),
        )
        .expect("pin_b");
        wb.call(
            cadio_model::commands::MATE,
            json!({
                "id": "pin_c",
                "parent": a(&coupler, [3.0, 0.0, 0.0]),
                "child": a(&rocker, [3.0, 0.0, 0.0]),
                "kind": { "kind": "coincident" }
            }),
        )
        .expect("pin_c");
        wb.call(
            cadio_model::commands::MATE,
            json!({
                "id": "pin_d",
                "parent": a(&ground, [4.0, 0.0, 0.0]),
                "child": a(&rocker, [0.0, 0.0, 0.0]),
                "kind": { "kind": "coincident" }
            }),
        )
        .expect("pin_d");

        (wb, ground, crank, coupler, rocker)
    }

    fn create_slider_workbench() -> (Workbench, String, String) {
        let mut wb = Workbench::new();
        setup_viewport(&mut wb);
        let def = wb
            .call(
                "doc.create_body",
                json!({"width": 10.0, "height": 4.0, "above": 2.0, "below": 1.0}),
            )
            .expect("create_body")
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();

        let base = wb
            .call(
                "doc.occurrence",
                json!({"definition": def, "x": 0.0, "y": 0.0, "z": 0.0}),
            )
            .expect("base")
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let carriage = wb
            .call(
                "doc.occurrence",
                json!({"definition": def, "x": 12.0, "y": 0.0, "z": 0.0}),
            )
            .expect("carriage")
            .result["id"]
            .as_str()
            .unwrap()
            .to_owned();

        wb.call(
            cadio_model::commands::MATE,
            json!({
                "id": "slide_x",
                "parent": {
                    "entity": base,
                    "origin": [0.0, 0.0, 0.0],
                    "normal": [1.0, 0.0, 0.0],
                    "ref_axis": [0.0, 1.0, 0.0],
                    "label": ""
                },
                "child": {
                    "entity": carriage,
                    "origin": [0.0, 0.0, 0.0],
                    "normal": [1.0, 0.0, 0.0],
                    "ref_axis": [0.0, 1.0, 0.0],
                    "label": ""
                },
                "kind": { "kind": "slider", "offset": 12.0 }
            }),
        )
        .expect("slide_x");

        (wb, base, carriage)
    }

    #[test]
    fn revolute_drag_projects_angular_delta_propagates_closed_loop_and_commits_single_undo() {
        let (mut wb, _ground, crank, coupler, rocker) = create_four_bar_workbench();
        wb.call("select.entity", json!({"entity": crank}))
            .expect("select crank");

        let joint = active_joint(&wb).expect("active revolute joint");
        assert_eq!(joint.mate_id, "crank_drive");
        assert_eq!(joint.kind, JointKind::Revolute);
        assert_eq!(
            tag_label(joint.kind, joint.value, joint.unit_label),
            "↻ 60.0° ↔"
        );

        let prims = primitives(&wb);
        assert!(
            prims
                .iter()
                .any(|p| matches!(p.kind, gpu::GizmoMeshKind::Ring { .. })),
            "revolute joint must emit a 3D Ring primitive"
        );

        let cam = *wb.session().view().camera();
        let vp = wb.session().view().viewport();
        let wpp = m::world_per_px_at(&cam, vp, joint.origin).expect("wpp");
        let (u, v) = m::ring_basis(joint.axis);
        let ring_pt = |rad: f32| {
            cam.project(
                joint.origin + (u * rad.cos() + v * rad.sin()) * (JOINT_RING_RADIUS_PX * wpp),
                vp,
            )
            .expect("project ring point")
            .screen
        };

        let start = ring_pt(0.2);
        let initial_undo = wb.session().undo_depth();
        let initial_crank_spin = wb
            .session()
            .solved_mates()
            .unwrap()
            .placement(&crank)
            .unwrap()
            .spin;
        let initial_coupler = *wb
            .session()
            .solved_mates()
            .unwrap()
            .placement(&coupler)
            .unwrap();
        let initial_rocker = *wb
            .session()
            .solved_mates()
            .unwrap()
            .placement(&rocker)
            .unwrap();

        assert!(wb.begin_joint_drag_at([start.x, start.y]));
        assert!(wb.joint_drag_active());

        // Drag smoothly across 6 intermediate frames (+30 degrees total).
        for step in 1..=6 {
            let p = ring_pt(0.2 + (5.0_f32 * step as f32).to_radians());
            wb.move_joint_drag([p.x, p.y], false).expect("move drag");
        }

        // Verify live sweep arc primitive is emitted while dragging.
        let dragging_prims = primitives(&wb);
        assert!(dragging_prims.iter().any(|p| p.active
            && matches!(p.kind, gpu::GizmoMeshKind::Ring { sweep: Some((_, delta)), .. } if delta.to_degrees().abs() > 20.0)));

        // Verify closed-loop propagation updated coupler and rocker during drag.
        let solved_mid = wb.session().solved_mates().expect("solved mid");
        let moved_crank_spin = solved_mid.placement(&crank).unwrap().spin;
        let moved_coupler = *solved_mid.placement(&coupler).unwrap();
        let moved_rocker = *solved_mid.placement(&rocker).unwrap();
        assert!(
            (moved_crank_spin - (initial_crank_spin + 30.0)).abs() < 1.0,
            "expected crank ~90°, got {moved_crank_spin}"
        );
        assert!(
            (moved_coupler.x - initial_coupler.x).abs() > 0.1
                || (moved_coupler.y - initial_coupler.y).abs() > 0.1,
            "closed-loop coupler must propagate during drag"
        );
        assert!(
            (moved_rocker.spin - initial_rocker.spin).abs() > 0.5,
            "closed-loop rocker must propagate during drag"
        );

        // Release mouse: must commit exactly ONE atomic undo step.
        wb.end_joint_drag().expect("end drag");
        assert!(!wb.joint_drag_active());
        assert_eq!(wb.session().undo_depth(), initial_undo + 1);

        // Cmd+Z must restore the exact pre-drag pose across the whole linkage.
        wb.call("doc.undo", json!({})).expect("undo");
        let restored = wb.session().solved_mates().expect("restored solved");
        assert!((restored.placement(&crank).unwrap().spin - initial_crank_spin).abs() < 1e-4);
        assert!((restored.placement(&coupler).unwrap().x - initial_coupler.x).abs() < 1e-4);
        assert!((restored.placement(&rocker).unwrap().spin - initial_rocker.spin).abs() < 1e-4);
    }

    #[test]
    fn slider_drag_projects_signed_linear_delta_and_commits_single_undo() {
        let (mut wb, _base, carriage) = create_slider_workbench();
        wb.call("select.entity", json!({"entity": carriage}))
            .expect("select carriage");

        let joint = active_joint(&wb).expect("active slider joint");
        assert_eq!(joint.mate_id, "slide_x");
        assert_eq!(joint.kind, JointKind::Slider);
        assert_eq!(
            tag_label(joint.kind, joint.value, joint.unit_label),
            "↔ 12.0 mm"
        );

        let prims = primitives(&wb);
        let arrow_count = prims
            .iter()
            .filter(|p| matches!(p.kind, gpu::GizmoMeshKind::Arrow { .. }))
            .count();
        assert_eq!(arrow_count, 2, "slider must emit bidirectional arrows");

        let cam = *wb.session().view().camera();
        let vp = wb.session().view().viewport();
        let wpp = m::world_per_px_at(&cam, vp, joint.origin).expect("wpp");
        let start = cam
            .project(joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp), vp)
            .expect("start screen")
            .screen;
        let end = cam
            .project(
                joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp + 8.0),
                vp,
            )
            .expect("end screen")
            .screen;

        let initial_undo = wb.session().undo_depth();
        assert!(wb.begin_joint_drag_at([start.x, start.y]));
        wb.move_joint_drag([end.x, end.y], true)
            .expect("snapped slider drag");
        wb.end_joint_drag().expect("end slider drag");

        assert_eq!(wb.session().undo_depth(), initial_undo + 1);
        let moved_x = wb
            .session()
            .solved_mates()
            .unwrap()
            .placement(&carriage)
            .unwrap()
            .x;
        assert!(
            (moved_x - 20.0).abs() < 1e-3,
            "expected carriage at x=20.0 mm after +8 mm drag, got {moved_x}"
        );

        wb.call("doc.undo", json!({})).expect("undo slider");
        let restored_x = wb
            .session()
            .solved_mates()
            .unwrap()
            .placement(&carriage)
            .unwrap()
            .x;
        assert!((restored_x - 12.0).abs() < 1e-3);
    }

    #[test]
    fn leader_geometry_maintains_45_degree_angle_and_stays_in_viewport() {
        let (mut wb, _base, carriage) = create_slider_workbench();
        wb.call("select.entity", json!({"entity": carriage}))
            .expect("select carriage");
        let joint = active_joint(&wb).expect("joint");
        let cam = *wb.session().view().camera();
        let vp = wb.session().view().viewport();
        let t = crate::theme::tokens(false);

        let geom = leader_geometry(&joint, &cam, vp, t.text_ui).expect("leader geometry");
        let dx = (geom.elbow.x - geom.anchor.x).abs();
        let dy = (geom.elbow.y - geom.anchor.y).abs();
        assert!(
            (dx - dy).abs() < 1.0,
            "leader diagonal must be 45° (dx={dx}, dy={dy})"
        );
        assert!(geom.tag_pos.x >= 0.0 && geom.tag_pos.x + geom.tag_size[0] <= vp.width);
        assert!(geom.tag_pos.y >= 0.0 && geom.tag_pos.y + geom.tag_size[1] <= vp.height);
        assert_eq!(geom.label, "↔ 12.0 mm");
    }

    #[test]
    fn clicking_joint_without_dragging_leaves_undo_stack_untouched() {
        let (mut wb, _base, carriage) = create_slider_workbench();
        wb.call("select.entity", json!({"entity": carriage}))
            .expect("select carriage");
        let joint = active_joint(&wb).expect("joint");
        let cam = *wb.session().view().camera();
        let vp = wb.session().view().viewport();
        let t = crate::theme::tokens(false);
        let geom = leader_geometry(&joint, &cam, vp, t.text_ui).expect("leader");

        let click = [
            geom.tag_pos.x + geom.tag_size[0] * 0.5,
            geom.tag_pos.y + geom.tag_size[1] * 0.5,
        ];
        let initial_undo = wb.session().undo_depth();
        assert!(wb.begin_joint_drag_at(click));
        wb.end_joint_drag().expect("end without move");
        assert_eq!(wb.session().undo_depth(), initial_undo);
    }

    #[test]
    fn parameter_bound_joint_drag_drives_parameter_fast_path_and_commits_single_undo() {
        let (mut wb, _base, carriage) = create_slider_workbench();
        wb.call(
            "doc.set_parameter",
            json!({"name": "stroke", "expr": "12.0"}),
        )
        .expect("set_parameter");
        let mate_rec_id = wb
            .session()
            .program()
            .iter()
            .rev()
            .find(|r| r.command == cadio_model::commands::MATE)
            .expect("mate record")
            .id
            .clone();
        wb.call(
            "doc.bind_parameter",
            json!({"target": format!("{mate_rec_id}.kind.offset"), "expr": "stroke"}),
        )
        .expect("bind_parameter");

        wb.call("select.entity", json!({"entity": carriage}))
            .expect("select carriage");
        let joint = active_joint(&wb).expect("bound slider joint");
        assert_eq!(
            joint.target,
            JointDriveTarget::Parameter {
                name: "stroke".to_owned(),
                mate_id: "slide_x".to_owned(),
            }
        );

        let cam = *wb.session().view().camera();
        let vp = wb.session().view().viewport();
        let wpp = m::world_per_px_at(&cam, vp, joint.origin).expect("wpp");
        let start = cam
            .project(joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp), vp)
            .expect("start")
            .screen;
        let mid = cam
            .project(
                joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp + 5.0),
                vp,
            )
            .expect("mid")
            .screen;
        let end = cam
            .project(
                joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp + 10.0),
                vp,
            )
            .expect("end")
            .screen;

        let initial_undo = wb.session().undo_depth();
        assert!(wb.begin_joint_drag_at([start.x, start.y]));
        wb.move_joint_drag([mid.x, mid.y], true).expect("mid drag");
        wb.move_joint_drag([end.x, end.y], true).expect("end drag");
        wb.end_joint_drag().expect("release");

        assert_eq!(wb.session().undo_depth(), initial_undo + 1);
        let stroke_val: f64 = wb
            .session()
            .parameters()
            .get("stroke")
            .expect("stroke param")
            .parse()
            .expect("numeric");
        assert!((stroke_val - 22.0).abs() < 1e-3, "got stroke={stroke_val}");

        wb.call("doc.undo", json!({})).expect("undo bound drag");
        let restored_val: f64 = wb
            .session()
            .parameters()
            .get("stroke")
            .expect("stroke param")
            .parse()
            .expect("numeric");
        assert!((restored_val - 12.0).abs() < 1e-3);
    }

    #[test]
    fn slider_readout_respects_document_unit() {
        let (mut wb, _base, carriage) = create_slider_workbench();
        wb.session_mut().set_units(cadio_model::Unit::Inch);
        wb.call("select.entity", json!({"entity": carriage}))
            .expect("select carriage");
        let joint = active_joint(&wb).expect("inch slider joint");
        assert_eq!(joint.unit_label, "in");
        assert_eq!(tag_label(joint.kind, 1.5, joint.unit_label), "↔ 1.5 in");
    }

    #[test]
    fn refused_drag_preserves_redo_history_and_undo_depth() {
        let (mut wb, _ground, crank, _coupler, _rocker) = create_four_bar_workbench();
        wb.call(
            cadio_model::commands::SET_MATE_VALUE,
            json!({"id": "crank_drive", "value": 70.0}),
        )
        .expect("set mate 70");
        wb.call("doc.undo", json!({})).expect("undo to seed redo");
        assert_eq!(wb.session().redo_depth(), 1);
        let undo_before = wb.session().undo_depth();

        wb.call("select.entity", json!({"entity": crank}))
            .expect("select crank");
        let joint = active_joint(&wb).expect("revolute joint");
        let cam = *wb.session().view().camera();
        let vp = wb.session().view().viewport();
        let t = crate::theme::tokens(false);
        let geom = leader_geometry(&joint, &cam, vp, t.text_ui).expect("leader");
        let start = [
            geom.tag_pos.x + geom.tag_size[0] * 0.5,
            geom.tag_pos.y + geom.tag_size[1] * 0.5,
        ];
        assert!(wb.begin_joint_drag_at(start));
        // Pointing at a non-existent mate target forces the first apply_motion_value to fail.
        if let Some(drag) = wb.gizmo_mut().joint.drag.as_mut() {
            drag.joint.target = JointDriveTarget::Mate {
                mate_id: "missing_mate".to_owned(),
            };
        }
        assert!(
            wb.move_joint_drag([start[0] + 40.0, start[1]], false)
                .is_err()
        );
        wb.end_joint_drag().expect("end failed drag");

        assert_eq!(wb.session().undo_depth(), undo_before);
        assert_eq!(
            wb.session().redo_depth(),
            1,
            "failed drag must not discard existing redo history"
        );
    }

    #[test]
    fn configuration_overridden_parameter_is_not_offered_for_joint_drag() {
        let (mut wb, _base, carriage) = create_slider_workbench();
        wb.call(
            "doc.set_parameter",
            json!({"name": "stroke", "expr": "12.0"}),
        )
        .expect("set_parameter");
        let mate_rec_id = wb
            .session()
            .program()
            .iter()
            .rev()
            .find(|r| r.command == cadio_model::commands::MATE)
            .expect("mate record")
            .id
            .clone();
        wb.call(
            "doc.bind_parameter",
            json!({"target": format!("{mate_rec_id}.kind.offset"), "expr": "stroke"}),
        )
        .expect("bind_parameter");
        wb.call(
            "doc.set_configuration",
            json!({"name": "long", "parameters": {"stroke": 24.0}}),
        )
        .expect("set_configuration");
        wb.call("doc.activate_configuration", json!({"name": "long"}))
            .expect("activate_configuration");
        wb.call("select.entity", json!({"entity": carriage}))
            .expect("select carriage");
        assert!(
            active_joint(&wb).is_none(),
            "configuration-overridden joint parameter must not silently mutate base parameter"
        );
    }

    #[test]
    fn undo_during_active_joint_drag_ends_edit_and_restores_pre_drag_pose() {
        let (mut wb, _base, carriage) = create_slider_workbench();
        wb.call("select.entity", json!({"entity": carriage}))
            .expect("select carriage");
        let joint = active_joint(&wb).expect("slider joint");
        let cam = *wb.session().view().camera();
        let vp = wb.session().view().viewport();
        let wpp = m::world_per_px_at(&cam, vp, joint.origin).expect("wpp");
        let start = cam
            .project(joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp), vp)
            .expect("start")
            .screen;
        let moved = cam
            .project(
                joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp + 6.0),
                vp,
            )
            .expect("moved")
            .screen;
        let after = cam
            .project(
                joint.origin + joint.axis * (JOINT_ARROW_PX * 0.5 * wpp + 12.0),
                vp,
            )
            .expect("after")
            .screen;

        let initial_undo = wb.session().undo_depth();
        assert!(wb.begin_joint_drag_at([start.x, start.y]));
        wb.move_joint_drag([moved.x, moved.y], true).expect("drag");
        assert!(wb.joint_drag_active());

        // Pressing Cmd+Z before mouse release must end the active drag cleanly and restore 12.0.
        wb.call("doc.undo", json!({})).expect("mid-drag undo");
        assert!(!wb.joint_drag_active());
        assert_eq!(wb.session().undo_depth(), initial_undo);
        assert_eq!(wb.session().redo_depth(), 1);
        let restored_x = wb
            .session()
            .solved_mates()
            .unwrap()
            .placement(&carriage)
            .unwrap()
            .x;
        assert!((restored_x - 12.0).abs() < 1e-3);

        // Subsequent mouse moves before mouse release must be no-ops and preserve redo.
        wb.move_joint_drag([after.x, after.y], true)
            .expect("post-undo move is no-op");
        wb.end_joint_drag().expect("post-undo release is no-op");
        assert_eq!(wb.session().redo_depth(), 1);
        let still_x = wb
            .session()
            .solved_mates()
            .unwrap()
            .placement(&carriage)
            .unwrap()
            .x;
        assert!((still_x - 12.0).abs() < 1e-3);
    }
}
