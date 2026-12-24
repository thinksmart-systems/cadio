//! World-space manipulators, screen projection and shared GPU primitives.
use crate::{
    session::{
        Feature, PENDING_ID, Placement, Registry, Session,
        params::{self, ParamRow},
    },
    theme::{Rgba, Tokens},
};
use cadio_viewer::{CameraState, Point2, SceneEntity, Vec3, Viewport};
use serde_json::{Value, json};
mod handles;
pub(crate) use handles::handles;
pub(crate) const DIM_ARROW_PX: f32 = 56.0;
pub(crate) const MOVE_ARROW_PX: f32 = 64.0;
pub(crate) const MOVE_HUB_PX: f32 = 6.0;
pub(crate) const RING_RADIUS_PX: f32 = 56.0;
pub(crate) const RING_TUBE_PX: f32 = 2.2;
pub(crate) const RING_TUBE_ACTIVE_PX: f32 = 3.0;
pub(crate) const RING_HIT_PX: f32 = 10.0;
pub(crate) const CLICK_TRAVEL_PX: f32 = 3.0;
pub(crate) fn clean_zero(val: f32) -> f32 {
    if val.abs() < 1e-4 { 0.0 } else { val }
}

pub(crate) fn wrap_pi(angle: f32) -> f32 {
    (angle + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

pub(crate) fn lift_color(base: Rgba, target: Rgba, factor: f32) -> Rgba {
    let t = factor.clamp(0.0, 1.0);
    Rgba {
        r: base.r + (target.r - base.r) * t,
        g: base.g + (target.g - base.g) * t,
        b: base.b + (target.b - base.b) * t,
        a: base.a,
    }
}

pub(crate) fn viewport_usable(viewport: Viewport) -> bool {
    viewport.width > 0.0
        && viewport.height > 0.0
        && viewport.width.is_finite()
        && viewport.height.is_finite()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GizmoMode {
    #[default]
    Dimension,
    Move,
    Rotate,
    Off,
}

impl GizmoMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dimension => "dimension",
            Self::Move => "move",
            Self::Rotate => "rotate",
            Self::Off => "off",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "dimension" | "dim" => Some(Self::Dimension),
            "move" | "translate" => Some(Self::Move),
            "rotate" | "rot" => Some(Self::Rotate),
            "off" | "none" => Some(Self::Off),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GizmoColor {
    AxisX,
    AxisY,
    AxisZ,
    Modify,
}

impl GizmoColor {
    pub(crate) fn resolve(self, t: &Tokens) -> Rgba {
        match self {
            Self::AxisX => t.axis_x,
            Self::AxisY => t.axis_y,
            Self::AxisZ => t.axis_z,
            Self::Modify => t.ok,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GizmoHandle {
    pub name: String,
    pub label: String,
    pub origin: Vec3,
    pub axis: Vec3,
    pub scale: f32,
    pub color: GizmoColor,
    pub row: ParamRow,
    pub is_session_edit: bool,
    pub is_context_preview: bool,
    pub triad: bool,
    pub is_rotate: bool,
}

impl GizmoHandle {
    pub fn is_bore(&self) -> bool {
        self.name == "gizmo:radius" && self.row.base["params"].get("hole_x").is_some()
    }
    pub fn input_scale(&self) -> f32 {
        if self.is_bore() { 2. } else { 1. }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProjectedGizmo {
    pub handle: GizmoHandle,
    pub start: Point2,
    pub tip: Point2,
    pub screen_dir: Point2,
    pub ppu: f32,
    pub depth: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct GizmoDrag {
    pub handle: GizmoHandle,
    pub start_screen: Point2,
    pub start_axis_t: Option<f32>,
    pub start_rad: Option<f32>,
    pub prev_rad: Option<f32>,
    pub unwrapped_delta_rad: f32,
    pub start_value: f32,
    pub current_value: f32,
    pub moved: bool,
}

pub(crate) fn world_per_px_at(
    camera: &CameraState,
    viewport: Viewport,
    origin: Vec3,
) -> Option<f32> {
    if !viewport_usable(viewport) {
        return None;
    }
    let (_, right, _) = camera.basis();
    let p0 = camera.project(origin, viewport)?;
    let p1 = camera.project(origin + right, viewport)?;
    let px_per_world = (p1.screen.x - p0.screen.x).hypot(p1.screen.y - p0.screen.y);
    if !px_per_world.is_finite() || px_per_world <= 1e-4 {
        return None;
    }
    Some(1.0 / px_per_world)
}

/// Match `gpu.rs::basis(axis)` verbatim so interactive angular drag and GPU sweep align 1:1.
pub(crate) fn ring_basis(axis: Vec3) -> (Vec3, Vec3) {
    let a = axis.normalize().unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    let helper = if a.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let u = a
        .cross(helper)
        .normalize()
        .unwrap_or(Vec3::new(0.0, 1.0, 0.0));
    let v = a.cross(u);
    (u, v)
}

pub(crate) fn ring_perimeter_dir(camera: &CameraState, origin: Vec3, axis: Vec3) -> Vec3 {
    let a = axis.normalize().unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    let to_eye = camera
        .view_from(origin)
        .normalize()
        .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    let in_plane = to_eye - a * to_eye.dot(a);
    if let Some(dir) = in_plane.normalize() {
        return dir;
    }
    let (_, cam_right, _) = camera.basis();
    let right_in_plane = cam_right - a * cam_right.dot(a);
    right_in_plane
        .normalize()
        .unwrap_or_else(|| ring_basis(a).0)
}

pub(crate) fn project_handle(
    handle: GizmoHandle,
    camera: &CameraState,
    viewport: Viewport,
) -> Option<ProjectedGizmo> {
    let world_per_px = world_per_px_at(camera, viewport, handle.origin)?;
    let p0 = camera.project(handle.origin, viewport)?;
    if handle.is_rotate {
        let perim = ring_perimeter_dir(camera, handle.origin, handle.axis);
        let tip_world = handle.origin + perim * (RING_RADIUS_PX * world_per_px);
        let p_tip = camera.project(tip_world, viewport)?;
        let dx = p_tip.screen.x - p0.screen.x;
        let dy = p_tip.screen.y - p0.screen.y;
        let len = dx.hypot(dy);
        let dir = if len >= 1e-3 && len.is_finite() {
            Point2::new(dx / len, dy / len)
        } else {
            Point2::new(1.0, 0.0)
        };
        return Some(ProjectedGizmo {
            handle,
            start: p0.screen,
            tip: p_tip.screen,
            screen_dir: dir,
            ppu: 1.0 / world_per_px,
            depth: p_tip.depth,
        });
    }

    let world_len = (if handle.triad {
        MOVE_ARROW_PX
    } else {
        DIM_ARROW_PX
    }) * world_per_px;
    let tip_world = handle.origin + handle.axis * world_len;
    let p_tip = camera.project(tip_world, viewport)?;
    let (s0, s_tip) = (p0.screen, p_tip.screen);
    let dx = s_tip.x - s0.x;
    let dy = s_tip.y - s0.y;
    let len = dx.hypot(dy);
    let dir = if len >= 1e-3 && len.is_finite() {
        Point2::new(dx / len, dy / len)
    } else {
        Point2::new(0.0, -1.0)
    };
    let ppu = len / world_len.max(1e-6);
    Some(ProjectedGizmo {
        handle,
        start: s0,
        tip: s_tip,
        screen_dir: dir,
        ppu,
        depth: p_tip.depth,
    })
}

/// True when the camera view direction at `origin` is nearly parallel to `axis`
/// (within ~11.5°), so ray-axis projection would amplify pointer noise and a linear
/// drag should commit to screen-space projection once at gesture start.
pub(crate) fn axis_is_grazing(camera: &CameraState, origin: Vec3, axis: Vec3) -> bool {
    let Some(a) = axis.normalize() else {
        return true;
    };
    let view_dir = camera
        .view_from(origin)
        .normalize()
        .unwrap_or(camera.basis().0 * -1.0);
    let b = a.dot(view_dir);
    (1.0 - b * b).abs() <= 0.04
}

pub(crate) fn axis_param_under_screen(
    camera: &CameraState,
    viewport: Viewport,
    origin: Vec3,
    axis: Vec3,
    screen: Point2,
) -> Option<f32> {
    let (r0, rd) = camera.ray(screen, viewport)?;
    let a = axis.normalize()?;
    let w0 = origin - r0;
    let b = a.dot(rd);
    let denom = 1.0 - b * b;
    if denom.abs() <= 1e-3 {
        return None;
    }
    let e = rd.dot(w0);
    let d = a.dot(w0);
    let t = (b * e - d) / denom;
    t.is_finite().then_some(t)
}

pub(crate) fn ring_plane_angle(
    camera: &CameraState,
    viewport: Viewport,
    origin: Vec3,
    axis: Vec3,
    screen: Point2,
) -> Option<f32> {
    let (_, rd) = camera.ray(screen, viewport)?;
    let a = axis.normalize()?;
    // Guard grazing rays where plane intersection jumps rapidly.
    if rd.dot(a).abs() <= 0.08 {
        return None;
    }
    let hit = camera.on_plane(screen, viewport, origin, a)?;
    let rel = hit - origin;
    if rel.length() <= 1e-4 {
        return None;
    }
    let (u, v) = ring_basis(a);
    let angle = rel.dot(v).atan2(rel.dot(u));
    angle.is_finite().then_some(angle)
}

pub(crate) fn dist_point_to_seg_2d(p: Point2, a: Point2, b: Point2) -> (f32, f32) {
    let abx = b.x - a.x;
    let aby = b.y - a.y;
    let len2 = abx * abx + aby * aby;
    let t = if len2 > 1e-6 {
        (((p.x - a.x) * abx + (p.y - a.y) * aby) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let cx = a.x + abx * t;
    let cy = a.y + aby * t;
    ((p.x - cx).hypot(p.y - cy), t)
}

pub(crate) fn snap_step(handle: &GizmoHandle, coarse: bool) -> f32 {
    if handle.is_rotate {
        if coarse { 15.0 } else { 0.1 }
    } else if coarse {
        1.0
    } else if handle.row.max <= 50.0 {
        0.05
    } else {
        0.1
    }
}

pub(crate) fn primitives(
    handles: &[GizmoHandle],
    camera: &CameraState,
    viewport: Viewport,
    tokens: &Tokens,
    drag: Option<&GizmoDrag>,
    hovered_name: Option<&str>,
) -> Vec<crate::gpu::GizmoPrimitive> {
    let active_name = drag.map(|d| d.handle.name.as_str());
    let mut out = Vec::new();

    if let Some(hub_handle) = handles.iter().find(|h| h.triad)
        && let Some(wpp) = world_per_px_at(camera, viewport, hub_handle.origin)
    {
        let hub_rgba = lift_color(tokens.body_face, tokens.on_accent, 0.35);
        let any_active = handles
            .iter()
            .any(|h| h.triad && active_name == Some(h.name.as_str()));
        out.push(crate::gpu::GizmoPrimitive {
            kind: crate::gpu::GizmoMeshKind::Hub {
                center: [
                    hub_handle.origin.x,
                    hub_handle.origin.y,
                    hub_handle.origin.z,
                ],
                radius: MOVE_HUB_PX * wpp,
            },
            colour: crate::gpu::linear(hub_rgba.r, hub_rgba.g, hub_rgba.b, 1.0),
            active: any_active,
            hovered: false,
        });
    }

    for handle in handles {
        let Some(wpp) = world_per_px_at(camera, viewport, handle.origin) else {
            continue;
        };
        let is_active = active_name == Some(handle.name.as_str());
        let is_hovered = hovered_name == Some(handle.name.as_str());
        let base = handle.color.resolve(tokens);
        let c = if is_active || is_hovered {
            lift_color(base, tokens.on_accent, 0.22)
        } else {
            base
        };
        let colour = crate::gpu::linear(c.r, c.g, c.b, c.a);

        if handle.is_rotate {
            let sweep = if is_active
                && let Some(drag) = drag
                && let Some(start_rad) = drag.start_rad
            {
                let delta_rad = (drag.current_value - drag.start_value).to_radians();
                Some((start_rad, delta_rad))
            } else {
                None
            };
            out.push(crate::gpu::GizmoPrimitive {
                kind: crate::gpu::GizmoMeshKind::Ring {
                    center: [handle.origin.x, handle.origin.y, handle.origin.z],
                    axis: [handle.axis.x, handle.axis.y, handle.axis.z],
                    major_radius: RING_RADIUS_PX * wpp,
                    tube_radius: (if is_active || is_hovered {
                        RING_TUBE_ACTIVE_PX
                    } else {
                        RING_TUBE_PX
                    }) * wpp,
                    sweep,
                },
                colour,
                active: is_active,
                hovered: is_hovered,
            });
        } else if handle.triad {
            out.push(crate::gpu::GizmoPrimitive {
                kind: crate::gpu::GizmoMeshKind::Arrow {
                    origin: [handle.origin.x, handle.origin.y, handle.origin.z],
                    axis: [handle.axis.x, handle.axis.y, handle.axis.z],
                    length: MOVE_ARROW_PX * wpp,
                    shaft_radius: (if is_active || is_hovered { 2.8 } else { 2.0 }) * wpp,
                    head_length: 15.0 * wpp,
                    head_radius: (if is_active || is_hovered { 7.0 } else { 5.8 }) * wpp,
                    anchor_radius: 0.0,
                },
                colour,
                active: is_active,
                hovered: is_hovered,
            });
        } else {
            out.push(crate::gpu::GizmoPrimitive {
                kind: crate::gpu::GizmoMeshKind::Arrow {
                    origin: [handle.origin.x, handle.origin.y, handle.origin.z],
                    axis: [handle.axis.x, handle.axis.y, handle.axis.z],
                    length: DIM_ARROW_PX * wpp,
                    shaft_radius: (if is_active || is_hovered { 2.6 } else { 1.8 }) * wpp,
                    head_length: 14.0 * wpp,
                    head_radius: (if is_active || is_hovered { 6.6 } else { 5.4 }) * wpp,
                    anchor_radius: 3.2 * wpp,
                },
                colour,
                active: is_active,
                hovered: is_hovered,
            });
        }
    }
    out
}

pub(crate) fn ring_under(
    handles: Vec<GizmoHandle>,
    camera: &CameraState,
    viewport: Viewport,
    screen: Point2,
) -> Option<GizmoHandle> {
    let mut tube_hits: Vec<(f32, f32, GizmoHandle)> = Vec::new();
    let mut near_hits: Vec<(f32, f32, GizmoHandle)> = Vec::new();

    for handle in handles {
        if !handle.is_rotate {
            continue;
        }
        let Some(wpp) = world_per_px_at(camera, viewport, handle.origin) else {
            continue;
        };
        let major_radius = RING_RADIUS_PX * wpp;
        let (u, v) = ring_basis(handle.axis);
        const STEPS: usize = 64;
        let mut min_dist = f32::INFINITY;
        let mut best_depth = f32::INFINITY;
        for i in 0..STEPS {
            let a0 = std::f32::consts::TAU * (i as f32) / (STEPS as f32);
            let a1 = std::f32::consts::TAU * ((i + 1) as f32) / (STEPS as f32);
            let w0 = handle.origin + (u * a0.cos() + v * a0.sin()) * major_radius;
            let w1 = handle.origin + (u * a1.cos() + v * a1.sin()) * major_radius;
            let (Some(p0), Some(p1)) = (camera.project(w0, viewport), camera.project(w1, viewport))
            else {
                continue;
            };
            let (dist, t) = dist_point_to_seg_2d(screen, p0.screen, p1.screen);
            if dist < min_dist {
                min_dist = dist;
                best_depth = p0.depth + (p1.depth - p0.depth) * t;
            }
        }
        if min_dist <= 4.5 {
            tube_hits.push((best_depth, min_dist, handle));
        } else if min_dist <= RING_HIT_PX {
            near_hits.push((min_dist, best_depth, handle));
        }
    }

    if !tube_hits.is_empty() {
        tube_hits.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
        return tube_hits.into_iter().next().map(|(_, _, h)| h);
    }
    near_hits.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    near_hits.into_iter().next().map(|(_, _, h)| h)
}

/// Hit-test linear Move/Dimension arrow shafts in screen space for crisp hover feedback.
pub(crate) fn arrow_under(
    handles: Vec<GizmoHandle>,
    camera: &CameraState,
    viewport: Viewport,
    screen: Point2,
) -> Option<GizmoHandle> {
    const ARROW_HIT_PX: f32 = 9.0;
    let mut best: Option<(f32, f32, GizmoHandle)> = None;
    for handle in handles {
        if handle.is_rotate || handle.is_bore() {
            continue;
        }
        let Some(proj) = project_handle(handle.clone(), camera, viewport) else {
            continue;
        };
        let (dist, _) = dist_point_to_seg_2d(screen, proj.start, proj.tip);
        if dist <= ARROW_HIT_PX
            && best
                .as_ref()
                .is_none_or(|(bd, bdepth, _)| dist < *bd || (dist == *bd && proj.depth < *bdepth))
        {
            best = Some((dist, proj.depth, handle));
        }
    }
    best.map(|(_, _, h)| h)
}

pub(crate) fn begin_drag(
    handle: GizmoHandle,
    camera: &CameraState,
    viewport: Viewport,
    screen: Point2,
) -> GizmoDrag {
    let (start_axis_t, start_rad, prev_rad) = if handle.is_rotate {
        if let Some(rad) = ring_plane_angle(camera, viewport, handle.origin, handle.axis, screen) {
            (None, Some(rad), Some(rad))
        } else {
            let perim = ring_perimeter_dir(camera, handle.origin, handle.axis);
            let (u, v) = ring_basis(handle.axis);
            let rad = perim.dot(v).atan2(perim.dot(u));
            (None, Some(rad), None)
        }
    } else {
        let start_axis_t = if axis_is_grazing(camera, handle.origin, handle.axis) {
            None
        } else {
            axis_param_under_screen(camera, viewport, handle.origin, handle.axis, screen)
        };
        (start_axis_t, None, None)
    };
    let start_value = handle.row.value;
    GizmoDrag {
        handle,
        start_screen: screen,
        start_axis_t,
        start_rad,
        prev_rad,
        unwrapped_delta_rad: 0.0,
        start_value,
        current_value: start_value,
        moved: false,
    }
}
pub(crate) fn drag_value(
    drag: &mut GizmoDrag,
    camera: &CameraState,
    viewport: Viewport,
    screen: Point2,
    coarse: bool,
) -> Option<f32> {
    let travel = (screen.x - drag.start_screen.x).hypot(screen.y - drag.start_screen.y);
    let moved = drag.moved || travel > CLICK_TRAVEL_PX;
    if !moved {
        return None;
    }
    drag.moved = true;

    let delta_value = if drag.handle.is_rotate {
        let delta_rad = if let (Some(prev), Some(curr)) = (
            drag.prev_rad,
            ring_plane_angle(
                camera,
                viewport,
                drag.handle.origin,
                drag.handle.axis,
                screen,
            ),
        ) {
            let step = wrap_pi(curr - prev);
            let next_unwrapped = drag.unwrapped_delta_rad + step;
            drag.prev_rad = Some(curr);
            drag.unwrapped_delta_rad = next_unwrapped;
            next_unwrapped
        } else {
            let angle_ref = drag.start_rad.unwrap_or(0.0);
            let (u, v) = ring_basis(drag.handle.axis);
            let (sin_a, cos_a) = angle_ref.sin_cos();
            let radial_dir = u * cos_a + v * sin_a;
            let wpp = world_per_px_at(camera, viewport, drag.handle.origin).unwrap_or(0.1);
            let grab_world = drag.handle.origin + radial_dir * (RING_RADIUS_PX * wpp);
            let tangent_3d = drag.handle.axis.cross(radial_dir).normalize().unwrap_or(v);
            if let (Some(p0), Some(p1)) = (
                camera.project(grab_world, viewport),
                camera.project(grab_world + tangent_3d * (wpp * 20.0), viewport),
            ) {
                let sdx = p1.screen.x - p0.screen.x;
                let sdy = p1.screen.y - p0.screen.y;
                let slen = sdx.hypot(sdy);
                if slen > 1e-3 {
                    let tx = sdx / slen;
                    let ty = sdy / slen;
                    let px_along = (screen.x - drag.start_screen.x) * tx
                        + (screen.y - drag.start_screen.y) * ty;
                    px_along / RING_RADIUS_PX
                } else {
                    return None;
                }
            } else {
                return None;
            }
        };
        delta_rad.to_degrees()
    } else if let Some(t0) = drag.start_axis_t {
        let t1 = axis_param_under_screen(
            camera,
            viewport,
            drag.handle.origin,
            drag.handle.axis,
            screen,
        )?;
        t1 - t0
    } else {
        let proj = project_handle(drag.handle.clone(), camera, viewport)?;
        let d = Point2::new(
            screen.x - drag.start_screen.x,
            screen.y - drag.start_screen.y,
        );
        if proj.ppu > 1e-3 {
            (d.x * proj.screen_dir.x + d.y * proj.screen_dir.y) / proj.ppu
        } else {
            return None;
        }
    };

    let raw = drag.start_value + delta_value * drag.handle.scale;
    let step = snap_step(&drag.handle, coarse);
    let next = ((raw / step).round() * step).clamp(drag.handle.row.min, drag.handle.row.max);

    Some(next)
}
