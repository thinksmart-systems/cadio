//! 3D direct manipulation gizmos (`Dimension` arrows, `Move` triad, and `Rotate` rings):
//! camera-distance 3D world sizing with perspective foreshortening, ray-axis and ray-plane
//! drag projection, single-step undo grouping, inline numeric entry, and CPU 2D fallback.

use cadio_model::Point3;
use cadio_viewer::{CameraState, Point2, SceneEntity, Vec3, Viewport};
use gpui_kit::{
    FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, Pixels,
    Point, Rgba, Window, div, prelude::*, px,
};
use serde_json::{Value, json};

use crate::handles::named;
use crate::session::params::{self, ParamRow};
use crate::session::{Feature, PENDING_ID, Placement, UiSnapshot};
use crate::theme::Tokens;

use super::Shell;
use super::task_preview::TASK_PREVIEW_PREFIX;

const DIM_ARROW_PX: f32 = 56.0;
const MOVE_ARROW_PX: f32 = 64.0;
const MOVE_HUB_PX: f32 = 6.0;
const RING_RADIUS_PX: f32 = 56.0;
const RING_TUBE_PX: f32 = 2.2;
const RING_TUBE_ACTIVE_PX: f32 = 3.0;
const RING_HIT_PX: f32 = 10.0;
const CLICK_TRAVEL_PX: f32 = 3.0;
const KNOB_SIZE: f32 = 20.0;
const TRIAD_KNOB_SIZE: f32 = 20.0;

fn clean_zero(val: f32) -> f32 {
    if val.abs() < 1e-4 { 0.0 } else { val }
}

fn wrap_pi(angle: f32) -> f32 {
    (angle + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

fn lift_color(base: Rgba, target: Rgba, factor: f32) -> Rgba {
    let t = factor.clamp(0.0, 1.0);
    Rgba {
        r: base.r + (target.r - base.r) * t,
        g: base.g + (target.g - base.g) * t,
        b: base.b + (target.b - base.b) * t,
        a: base.a,
    }
}

fn shade_color(base: Rgba, factor: f32) -> Rgba {
    let k = factor.clamp(0.0, 1.0);
    Rgba {
        r: base.r * k,
        g: base.g * k,
        b: base.b * k,
        a: base.a,
    }
}

fn viewport_usable(viewport: Viewport) -> bool {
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
pub(super) enum GizmoColor {
    AxisX,
    AxisY,
    AxisZ,
    Modify,
}

impl GizmoColor {
    pub(super) fn resolve(self, t: &Tokens) -> Rgba {
        match self {
            Self::AxisX => t.axis_x,
            Self::AxisY => t.axis_y,
            Self::AxisZ => t.axis_z,
            Self::Modify => t.ok,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct GizmoHandle {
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

#[derive(Clone, Debug)]
pub(super) struct ProjectedGizmo {
    pub handle: GizmoHandle,
    pub start: Point2,
    pub tip: Point2,
    pub screen_dir: Point2,
    pub ppu: f32,
    pub depth: f32,
}

#[derive(Clone, Debug)]
pub(super) struct GizmoDrag {
    pub handle: GizmoHandle,
    pub start_screen: Point2,
    pub start_axis_t: Option<f32>,
    pub start_rad: Option<f32>,
    pub prev_rad: Option<f32>,
    pub unwrapped_delta_rad: f32,
    pub start_value: f32,
    pub current_value: f32,
    pub moved: bool,
    pub preview_entity: Option<(String, SceneEntity)>,
}

#[derive(Clone, Debug)]
pub(super) struct GizmoInlineInput {
    pub handle: GizmoHandle,
    pub buffer: String,
    pub pristine: bool,
}

#[derive(Clone, Debug)]
pub(super) struct GizmoPaintItem {
    pub start: Point<Pixels>,
    pub tip: Point<Pixels>,
    pub dir: Point2,
    pub color: Rgba,
    pub light_color: Rgba,
    pub shade_color: Rgba,
    pub ridge_color: Rgba,
    pub hub_color: Rgba,
    pub hub_bg: Rgba,
    pub active: bool,
    pub hovered: bool,
    pub triad: bool,
    pub is_rotate: bool,
    pub ring_segments: Vec<Vec<Point<Pixels>>>,
    pub sweep_poly: Vec<Point<Pixels>>,
    pub sweep_color: Rgba,
    pub depth: f32,
}

fn entity_world_bounds(entity: &SceneEntity) -> Option<(Vec3, Vec3)> {
    let mut min = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut max = Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut any = false;
    let mut consider = |p: Vec3| {
        if !p.is_finite() {
            return;
        }
        any = true;
        min.x = min.x.min(p.x);
        min.y = min.y.min(p.y);
        min.z = min.z.min(p.z);
        max.x = max.x.max(p.x);
        max.y = max.y.max(p.y);
        max.z = max.z.max(p.z);
    };
    for ring in &entity.faces {
        for &p in ring {
            consider(p);
        }
    }
    for curve in &entity.edges {
        for p in curve.sampled_between() {
            consider(p);
        }
    }
    any.then_some((min, max))
}

fn place_point(placement: Placement, p: Vec3) -> Vec3 {
    let out = placement.apply(Point3::new(f64::from(p.x), f64::from(p.y), f64::from(p.z)));
    Vec3::new(out.x as f32, out.y as f32, out.z as f32)
}

fn place_dir(placement: Placement, d: Vec3) -> Vec3 {
    let p0 = placement.apply(Point3::new(0.0, 0.0, 0.0));
    let p1 = placement.apply(Point3::new(f64::from(d.x), f64::from(d.y), f64::from(d.z)));
    Vec3::new(
        (p1.x - p0.x) as f32,
        (p1.y - p0.y) as f32,
        (p1.z - p0.z) as f32,
    )
    .normalize()
    .unwrap_or(d)
}

fn bounds_face_anchor(min: Vec3, max: Vec3, dir: Vec3) -> Vec3 {
    let center = Vec3::new(
        (min.x + max.x) * 0.5,
        (min.y + max.y) * 0.5,
        (min.z + max.z) * 0.5,
    );
    let d = dir.normalize().unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    let half = 0.5
        * (d.x.abs() * (max.x - min.x) + d.y.abs() * (max.y - min.y) + d.z.abs() * (max.z - min.z));
    center + d * half
}

fn plane_axes(plane_word: Option<&str>) -> (Vec3, Vec3, Vec3) {
    let plane =
        cadio_model::commands::plane(plane_word).unwrap_or_else(|_| cadio_model::Plane::xy());
    let u = plane.x_axis;
    let v = plane.y_axis();
    let n = plane.normal;
    (
        Vec3::new(u.x as f32, u.y as f32, u.z as f32),
        Vec3::new(v.x as f32, v.y as f32, v.z as f32),
        Vec3::new(n.x as f32, n.y as f32, n.z as f32),
    )
}

fn find_row<'a>(rows: &'a [ParamRow], key: &str) -> Option<&'a ParamRow> {
    rows.iter().find(|row| row.key == key)
}

fn push_move_triad(
    out: &mut Vec<GizmoHandle>,
    rows: &[ParamRow],
    min: Vec3,
    max: Vec3,
    is_session_edit: bool,
) {
    let hub = Vec3::new(
        (min.x + max.x) * 0.5,
        (min.y + max.y) * 0.5,
        (min.z + max.z) * 0.5,
    );
    for (key, axis_label, dir, color) in [
        ("x", "X", Vec3::new(1.0, 0.0, 0.0), GizmoColor::AxisX),
        ("y", "Y", Vec3::new(0.0, 1.0, 0.0), GizmoColor::AxisY),
        ("z", "Z", Vec3::new(0.0, 0.0, 1.0), GizmoColor::AxisZ),
    ] {
        if let Some(row) = find_row(rows, key) {
            out.push(GizmoHandle {
                name: format!("gizmo:move:{key}"),
                label: axis_label.to_owned(),
                origin: hub,
                axis: dir,
                scale: 1.0,
                color,
                row: row.clone(),
                is_session_edit,
                is_context_preview: false,
                triad: true,
                is_rotate: false,
            });
        }
    }
}

fn push_rotate_rings(
    out: &mut Vec<GizmoHandle>,
    rows: &[ParamRow],
    min: Vec3,
    max: Vec3,
    is_session_edit: bool,
) {
    let center = Vec3::new(
        (min.x + max.x) * 0.5,
        (min.y + max.y) * 0.5,
        (min.z + max.z) * 0.5,
    );
    for (key, label, axis, color) in [
        ("tilt", "Tilt", Vec3::new(1.0, 0.0, 0.0), GizmoColor::AxisX),
        ("roll", "Roll", Vec3::new(0.0, 1.0, 0.0), GizmoColor::AxisY),
        ("spin", "Spin", Vec3::new(0.0, 0.0, 1.0), GizmoColor::AxisZ),
    ] {
        if let Some(row) = find_row(rows, key) {
            out.push(GizmoHandle {
                name: format!("gizmo:rotate:{key}"),
                label: label.to_owned(),
                origin: center,
                axis,
                scale: 1.0,
                color,
                row: row.clone(),
                is_session_edit,
                is_context_preview: false,
                triad: false,
                is_rotate: true,
            });
        }
    }
}

fn push_dimension_handles(
    out: &mut Vec<GizmoHandle>,
    command: &str,
    params: &Value,
    rows: &[ParamRow],
    bounds: (Vec3, Vec3),
    placement: Placement,
    is_session_edit: bool,
) {
    let (min, max) = bounds;
    let center = Vec3::new(
        (min.x + max.x) * 0.5,
        (min.y + max.y) * 0.5,
        (min.z + max.z) * 0.5,
    );
    let plane = params.get("plane").and_then(Value::as_str);
    let (local_u, local_v, local_n) = plane_axes(plane);
    let world_u = place_dir(placement, local_u);
    let world_v = place_dir(placement, local_v);
    let world_n = place_dir(placement, local_n);

    let dim_handle = |name: String,
                      label: String,
                      origin: Vec3,
                      axis: Vec3,
                      scale: f32,
                      color: GizmoColor,
                      row: &ParamRow| {
        GizmoHandle {
            name,
            label,
            origin,
            axis,
            scale,
            color,
            row: row.clone(),
            is_session_edit,
            is_context_preview: false,
            triad: false,
            is_rotate: false,
        }
    };

    match command {
        cadio_model::commands::CREATE_BODY => {
            if let Some(row) = find_row(rows, "above") {
                out.push(dim_handle(
                    "gizmo:above".to_owned(),
                    "Above".to_owned(),
                    bounds_face_anchor(min, max, world_n),
                    world_n,
                    1.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "width") {
                out.push(dim_handle(
                    "gizmo:width".to_owned(),
                    "Width".to_owned(),
                    bounds_face_anchor(min, max, world_u),
                    world_u,
                    2.0,
                    GizmoColor::AxisX,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "height") {
                out.push(dim_handle(
                    "gizmo:height".to_owned(),
                    "Height".to_owned(),
                    bounds_face_anchor(min, max, world_v),
                    world_v,
                    2.0,
                    GizmoColor::AxisY,
                    row,
                ));
            }
        }
        "doc.create_cylinder" => {
            if let Some(row) = find_row(rows, "height") {
                let axis = place_dir(placement, Vec3::new(0.0, 0.0, 1.0));
                out.push(dim_handle(
                    "gizmo:height".to_owned(),
                    "Height".to_owned(),
                    bounds_face_anchor(min, max, axis),
                    axis,
                    2.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "radius") {
                let axis = place_dir(placement, Vec3::new(1.0, 0.0, 0.0));
                out.push(dim_handle(
                    "gizmo:radius".to_owned(),
                    "Radius".to_owned(),
                    bounds_face_anchor(min, max, axis),
                    axis,
                    1.0,
                    GizmoColor::AxisX,
                    row,
                ));
            }
        }
        "doc.create_slot" => {
            if let Some(row) = find_row(rows, "height") {
                out.push(dim_handle(
                    "gizmo:height".to_owned(),
                    "Height".to_owned(),
                    bounds_face_anchor(min, max, world_n),
                    world_n,
                    2.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "length") {
                out.push(dim_handle(
                    "gizmo:length".to_owned(),
                    "Length".to_owned(),
                    bounds_face_anchor(min, max, world_u),
                    world_u,
                    2.0,
                    GizmoColor::AxisX,
                    row,
                ));
            }
        }
        cadio_model::commands::FILLET => {
            if let Some(row) = find_row(rows, "radius") {
                let corner = Vec3::new(max.x, min.y, center.z);
                let dir = Vec3::new(1.0, -1.0, 0.0)
                    .normalize()
                    .unwrap_or(Vec3::new(1.0, 0.0, 0.0));
                let inset = row.value.min((max.x - min.x).min(max.y - min.y) * 0.45)
                    * (2.0_f32.sqrt() - 1.0);
                let origin = corner - dir * inset;
                out.push(dim_handle(
                    "gizmo:radius".to_owned(),
                    "Fillet R".to_owned(),
                    origin,
                    dir,
                    1.0,
                    GizmoColor::Modify,
                    row,
                ));
            }
        }
        cadio_model::commands::SHELL => {
            if let Some(row) = find_row(rows, "wall") {
                out.push(dim_handle(
                    "gizmo:wall".to_owned(),
                    "Wall".to_owned(),
                    Vec3::new(max.x, center.y, max.z),
                    Vec3::new(-1.0, 0.0, 0.0),
                    1.0,
                    GizmoColor::Modify,
                    row,
                ));
            }
        }
        cadio_model::commands::CREATE_PROFILE => {
            if let Some(row) = find_row(rows, "above").or_else(|| find_row(rows, "below")) {
                out.push(dim_handle(
                    format!("gizmo:{}", row.key),
                    row.label.clone(),
                    bounds_face_anchor(min, max, world_n),
                    world_n,
                    1.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
        }
        "doc.cut_hole" => {
            if let Some(row) = find_row(rows, "radius") {
                let hx = params.get("hole_x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let hy = params.get("hole_y").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let anchor = place_point(placement, Vec3::new(hx + row.value, hy, 0.0));
                let rim = Vec3::new(anchor.x, anchor.y, max.z);
                out.push(dim_handle(
                    "gizmo:radius".to_owned(),
                    "Hole R".to_owned(),
                    rim,
                    place_dir(placement, Vec3::new(1.0, 0.0, 0.0)),
                    1.0,
                    GizmoColor::AxisX,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "above") {
                let axis = place_dir(placement, Vec3::new(0.0, 0.0, 1.0));
                out.push(dim_handle(
                    "gizmo:above".to_owned(),
                    "Above".to_owned(),
                    bounds_face_anchor(min, max, axis),
                    axis,
                    1.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
        }
        "doc.union_rod" => {
            if let Some(row) = find_row(rows, "reach") {
                let hx = params.get("hole_x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let hy = params.get("hole_y").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let axis = place_dir(placement, Vec3::new(0.0, 0.0, 1.0));
                let pt = place_point(placement, Vec3::new(hx, hy, 0.0));
                let anchor = Vec3::new(pt.x, pt.y, max.z);
                out.push(dim_handle(
                    "gizmo:reach".to_owned(),
                    "Reach".to_owned(),
                    anchor,
                    axis,
                    1.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "radius") {
                let axis = place_dir(placement, Vec3::new(1.0, 0.0, 0.0));
                out.push(dim_handle(
                    "gizmo:radius".to_owned(),
                    "Rod R".to_owned(),
                    bounds_face_anchor(min, max, axis),
                    axis,
                    1.0,
                    GizmoColor::AxisX,
                    row,
                ));
            }
        }
        "doc.revolve" => {
            if let Some(row) = find_row(rows, "height") {
                let axis = place_dir(placement, Vec3::new(0.0, 0.0, 1.0));
                out.push(dim_handle(
                    "gizmo:height".to_owned(),
                    "Height".to_owned(),
                    bounds_face_anchor(min, max, axis),
                    axis,
                    1.0,
                    GizmoColor::AxisZ,
                    row,
                ));
            }
            if let Some(row) = find_row(rows, "outer") {
                let axis = place_dir(placement, Vec3::new(1.0, 0.0, 0.0));
                out.push(dim_handle(
                    "gizmo:outer".to_owned(),
                    "Outer R".to_owned(),
                    bounds_face_anchor(min, max, axis),
                    axis,
                    1.0,
                    GizmoColor::AxisX,
                    row,
                ));
            }
        }
        "doc.place" => push_move_triad(out, rows, min, max, is_session_edit),
        _ => {}
    }

    if out.is_empty() {
        push_move_triad(out, rows, min, max, is_session_edit);
    }
    out.truncate(3);
}

fn fallback_bounds_from_params(command: &str, params: &Value) -> (Vec3, Vec3) {
    let num =
        |k: &str, def: f32| params.get(k).and_then(Value::as_f64).unwrap_or(def as f64) as f32;
    match command {
        cadio_model::commands::CREATE_BODY => {
            let hw = num("width", 20.0) * 0.5;
            let hh = num("height", 30.0) * 0.5;
            let below = num("below", 5.0);
            let above = num("above", 5.0);
            let plane = params.get("plane").and_then(Value::as_str);
            let (u, v, n) = plane_axes(plane);
            let corners = [
                u * -hw + v * -hh + n * -below,
                u * hw + v * -hh + n * -below,
                u * hw + v * hh + n * -below,
                u * -hw + v * hh + n * -below,
                u * -hw + v * -hh + n * above,
                u * hw + v * -hh + n * above,
                u * hw + v * hh + n * above,
                u * -hw + v * hh + n * above,
            ];
            let mut min = corners[0];
            let mut max = corners[0];
            for c in &corners[1..] {
                min.x = min.x.min(c.x);
                min.y = min.y.min(c.y);
                min.z = min.z.min(c.z);
                max.x = max.x.max(c.x);
                max.y = max.y.max(c.y);
                max.z = max.z.max(c.z);
            }
            (min, max)
        }
        "doc.create_cylinder" => {
            let r = num("radius", 1.0);
            let hh = num("height", 3.0) * 0.5;
            (Vec3::new(-r, -r, -hh), Vec3::new(r, r, hh))
        }
        "doc.create_slot" => {
            let hl = num("length", 40.0) * 0.5;
            let hw = num("width", 8.0) * 0.5;
            let hh = num("height", 20.0) * 0.5;
            (Vec3::new(-hl, -hw, -hh), Vec3::new(hl, hw, hh))
        }
        _ => (Vec3::new(-10.0, -10.0, -5.0), Vec3::new(10.0, 10.0, 5.0)),
    }
}

fn world_per_px_at(camera: &CameraState, viewport: Viewport, origin: Vec3) -> Option<f32> {
    if !viewport_usable(viewport) {
        return None;
    }
    let yaw = camera.yaw();
    let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
    let p0 = camera.project(origin, viewport)?;
    let p1 = camera.project(origin + right, viewport)?;
    let px_per_world = (p1.screen.x - p0.screen.x).hypot(p1.screen.y - p0.screen.y);
    if !px_per_world.is_finite() || px_per_world <= 1e-4 {
        return None;
    }
    Some(1.0 / px_per_world)
}

/// Match `gpu.rs::basis(axis)` verbatim so interactive angular drag and GPU sweep align 1:1.
fn ring_basis(axis: Vec3) -> (Vec3, Vec3) {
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

fn ring_perimeter_dir(camera: &CameraState, origin: Vec3, axis: Vec3) -> Vec3 {
    let a = axis.normalize().unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    let to_eye = camera
        .view_from(origin)
        .normalize()
        .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    let in_plane = to_eye - a * to_eye.dot(a);
    if let Some(dir) = in_plane.normalize() {
        return dir;
    }
    let yaw = camera.yaw();
    let cam_right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
    let right_in_plane = cam_right - a * cam_right.dot(a);
    right_in_plane
        .normalize()
        .unwrap_or_else(|| ring_basis(a).0)
}

fn project_handle(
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

fn axis_param_under_screen(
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

fn ring_plane_angle(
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

fn dist_point_to_seg_2d(p: Point2, a: Point2, b: Point2) -> (f32, f32) {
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

fn snap_step(handle: &GizmoHandle, coarse: bool) -> f32 {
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

pub(super) struct GizmoPaintState<'a> {
    pub handles: &'a [GizmoHandle],
    pub active_name: Option<&'a str>,
    pub hovered_name: Option<&'a str>,
    pub active_sweep: Option<(&'a str, f32, f32)>,
}

pub(super) fn build_paint_items(
    t: &Tokens,
    state: GizmoPaintState<'_>,
    camera: &CameraState,
    viewport: Viewport,
    origin: Point<Pixels>,
) -> Vec<GizmoPaintItem> {
    if !viewport_usable(viewport) || state.handles.is_empty() {
        return Vec::new();
    }
    let mut items: Vec<GizmoPaintItem> = state
        .handles
        .iter()
        .filter_map(|handle| {
            let proj = project_handle(handle.clone(), camera, viewport)?;
            let base = proj.handle.color.resolve(t);
            let active = state.active_name == Some(proj.handle.name.as_str());
            let hovered = state.hovered_name == Some(proj.handle.name.as_str());
            let mut ring_segments = Vec::new();
            let mut sweep_poly = Vec::new();

            if proj.handle.is_rotate
                && let Some(wpp) = world_per_px_at(camera, viewport, proj.handle.origin)
            {
                let radius = RING_RADIUS_PX * wpp;
                let (u, v) = ring_basis(proj.handle.axis);
                const STEPS: usize = 64;
                let mut current_strip: Vec<Point<Pixels>> = Vec::new();
                for i in 0..=STEPS {
                    let a = std::f32::consts::TAU * (i as f32) / (STEPS as f32);
                    let world = proj.handle.origin + (u * a.cos() + v * a.sin()) * radius;
                    if let Some(p) = camera.project(world, viewport) {
                        current_strip.push(gpui_kit::point(
                            origin.x + px(p.screen.x),
                            origin.y + px(p.screen.y),
                        ));
                    } else if current_strip.len() >= 2 {
                        ring_segments.push(std::mem::take(&mut current_strip));
                    } else {
                        current_strip.clear();
                    }
                }
                if current_strip.len() >= 2 {
                    ring_segments.push(current_strip);
                }

                if let Some((sweep_name, start_rad, delta_rad)) = state.active_sweep
                    && sweep_name == proj.handle.name
                    && delta_rad.abs() > 1e-4
                    && let Some(center_proj) = camera.project(proj.handle.origin, viewport)
                {
                    let arc_steps = ((delta_rad.abs() / std::f32::consts::TAU) * 48.0)
                        .ceil()
                        .clamp(4.0, 96.0) as usize;
                    let mut pts = Vec::with_capacity(arc_steps + 2);
                    pts.push(gpui_kit::point(
                        origin.x + px(center_proj.screen.x),
                        origin.y + px(center_proj.screen.y),
                    ));
                    let mut all_ok = true;
                    for i in 0..=arc_steps {
                        let a = start_rad + delta_rad * (i as f32 / arc_steps as f32);
                        let world = proj.handle.origin + (u * a.cos() + v * a.sin()) * radius;
                        if let Some(p) = camera.project(world, viewport) {
                            pts.push(gpui_kit::point(
                                origin.x + px(p.screen.x),
                                origin.y + px(p.screen.y),
                            ));
                        } else {
                            all_ok = false;
                            break;
                        }
                    }
                    if all_ok && pts.len() >= 3 {
                        sweep_poly = pts;
                    }
                }
            }

            Some(GizmoPaintItem {
                start: gpui_kit::point(origin.x + px(proj.start.x), origin.y + px(proj.start.y)),
                tip: gpui_kit::point(origin.x + px(proj.tip.x), origin.y + px(proj.tip.y)),
                dir: proj.screen_dir,
                color: base,
                light_color: lift_color(base, t.on_accent, 0.24),
                shade_color: shade_color(base, 0.84),
                ridge_color: lift_color(base, t.on_accent, 0.38),
                hub_color: t.ink,
                hub_bg: t.card,
                active,
                hovered,
                triad: proj.handle.triad,
                is_rotate: proj.handle.is_rotate,
                ring_segments,
                sweep_poly,
                sweep_color: Rgba { a: 0.24, ..base },
                depth: proj.depth,
            })
        })
        .collect();
    items.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    items
}

fn paint_circle(window: &mut Window, center: Point<Pixels>, radius: f32, color: Rgba) {
    let mut ring = PathBuilder::fill();
    let cx = f32::from(center.x);
    let cy = f32::from(center.y);
    let steps = 16;
    for i in 0..steps {
        let angle = (i as f32) * std::f32::consts::TAU / (steps as f32);
        let p = gpui_kit::point(px(cx + angle.cos() * radius), px(cy + angle.sin() * radius));
        if i == 0 {
            ring.move_to(p);
        } else {
            ring.line_to(p);
        }
    }
    ring.close();
    if let Ok(path) = ring.build() {
        window.paint_path(path, color);
    }
}

fn offset_pt(
    origin: Point<Pixels>,
    dir: Point2,
    along: f32,
    perp: Point2,
    across: f32,
) -> Point<Pixels> {
    gpui_kit::point(
        px(f32::from(origin.x) + dir.x * along + perp.x * across),
        px(f32::from(origin.y) + dir.y * along + perp.y * across),
    )
}

fn stroke_seg(window: &mut Window, a: Point<Pixels>, b: Point<Pixels>, width: f32, color: Rgba) {
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(a);
    path.line_to(b);
    if let Ok(built) = path.build() {
        window.paint_path(built, color);
    }
}

fn stroke_polyline(window: &mut Window, points: &[Point<Pixels>], width: f32, color: Rgba) {
    let Some(first) = points.first() else {
        return;
    };
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(*first);
    for &p in &points[1..] {
        path.line_to(p);
    }
    if let Ok(built) = path.build() {
        window.paint_path(built, color);
    }
}

fn fill_poly(window: &mut Window, points: &[Point<Pixels>], color: Rgba) {
    if points.len() < 3 {
        return;
    }
    let mut poly = PathBuilder::fill();
    poly.move_to(points[0]);
    for &p in &points[1..] {
        poly.line_to(p);
    }
    poly.close();
    if let Ok(built) = poly.build() {
        window.paint_path(built, color);
    }
}

pub(super) fn paint_gizmos(window: &mut Window, items: &[GizmoPaintItem], halo: Rgba) {
    let soft_shaft_halo = Rgba { a: 0.42, ..halo };
    let arrow_halo = Rgba { a: 0.50, ..halo };
    let pin_halo = Rgba { a: 0.45, ..halo };

    for item in items {
        let active_or_hover = item.active || item.hovered;
        if item.is_rotate {
            if item.sweep_poly.len() >= 3 {
                fill_poly(window, &item.sweep_poly, item.sweep_color);
            }
            let width = if active_or_hover { 3.0 } else { 2.2 };
            for seg in &item.ring_segments {
                stroke_polyline(window, seg, width + 1.6, soft_shaft_halo);
                stroke_polyline(window, seg, width, item.color);
            }
            continue;
        }

        let span = (f32::from(item.tip.x) - f32::from(item.start.x))
            .hypot(f32::from(item.tip.y) - f32::from(item.start.y));
        if span < 2.0 {
            if !item.triad {
                paint_circle(window, item.tip, 5.4, arrow_halo);
                paint_circle(window, item.tip, 4.0, item.light_color);
            }
            continue;
        }

        let perp = Point2::new(-item.dir.y, item.dir.x);
        if item.triad {
            let shaft_end = offset_pt(item.tip, item.dir, -(TRIAD_KNOB_SIZE * 0.5), perp, 0.0);
            stroke_seg(window, item.start, shaft_end, 3.8, soft_shaft_halo);
            let width = if active_or_hover { 3.0 } else { 2.4 };
            stroke_seg(window, item.start, shaft_end, width, item.color);
            continue;
        }

        let head_len = if active_or_hover { 16.0 } else { 14.0 };
        let head_half = if active_or_hover { 6.2 } else { 5.4 };
        let tip_ext = if active_or_hover { 3.0 } else { 2.0 };
        let tip = offset_pt(item.tip, item.dir, tip_ext, perp, 0.0);
        let base_center = offset_pt(tip, item.dir, -head_len, perp, 0.0);
        let notch = offset_pt(tip, item.dir, -(head_len * 0.74), perp, 0.0);
        let left = offset_pt(base_center, item.dir, 0.0, perp, head_half);
        let right = offset_pt(base_center, item.dir, 0.0, perp, -head_half);

        stroke_seg(window, item.start, notch, 3.8, soft_shaft_halo);
        let shaft_w = if active_or_hover { 2.8 } else { 2.2 };
        stroke_seg(window, item.start, notch, shaft_w, item.color);

        paint_circle(window, item.start, 4.0, pin_halo);
        paint_circle(window, item.start, 2.7, item.color);
        paint_circle(window, item.start, 1.0, item.light_color);

        let halo_poly = [
            offset_pt(tip, item.dir, 1.6, perp, 0.0),
            offset_pt(left, item.dir, -1.1, perp, 1.3),
            offset_pt(notch, item.dir, -1.0, perp, 0.0),
            offset_pt(right, item.dir, -1.1, perp, -1.3),
        ];
        fill_poly(window, &halo_poly, arrow_halo);
        fill_poly(window, &[tip, left, notch], item.light_color);
        fill_poly(window, &[tip, notch, right], item.shade_color);
        stroke_seg(
            window,
            notch,
            offset_pt(tip, item.dir, -1.0, perp, 0.0),
            1.0,
            item.ridge_color,
        );
    }

    if let Some(triad_hub) = items.iter().find(|item| item.triad) {
        paint_circle(window, triad_hub.start, 6.2, arrow_halo);
        paint_circle(window, triad_hub.start, 4.6, triad_hub.hub_bg);
        paint_circle(window, triad_hub.start, 2.5, triad_hub.hub_color);
    }
}

impl Shell {
    pub(super) fn active_gizmo_handles(&self) -> Vec<GizmoHandle> {
        if self.sketch.is_some()
            || self.picker.is_some()
            || self.is_new_document()
            || self.gizmo_mode == GizmoMode::Off
        {
            return Vec::new();
        }
        let scene = self.scene();

        // Priority 1: Active pending build.
        if let Some(pending) = self.session.pending() {
            let rows = params::pending_rows(&self.registry, Some(pending));
            let (min, max) = scene
                .iter()
                .find(|e| e.visible && e.id.to_string() == PENDING_ID)
                .and_then(entity_world_bounds)
                .unwrap_or_else(|| fallback_bounds_from_params(&pending.command, &pending.params));
            let mut out = Vec::new();
            push_dimension_handles(
                &mut out,
                &pending.command,
                &pending.params,
                &rows,
                (min, max),
                Placement::default(),
                false,
            );
            return out;
        }

        // Priority 2: Active open task card.
        if let Some(task) = self.task.as_ref() {
            let fields = params::task_fields(&self.registry, &task.command, &task.params);
            let rows: Vec<ParamRow> = fields
                .into_iter()
                .filter_map(|f| match f.kind {
                    params::TaskFieldKind::Number { row, .. } => Some(row),
                    _ => None,
                })
                .collect();
            if rows.is_empty() {
                return Vec::new();
            }
            let target_id = ["id", "a", "target", "first"]
                .iter()
                .find_map(|key| task.params.get(*key).and_then(Value::as_str));
            let bounds = scene
                .iter()
                .find(|e| e.visible && e.id.to_string().starts_with(TASK_PREVIEW_PREFIX))
                .and_then(entity_world_bounds)
                .or_else(|| {
                    target_id.and_then(|id| {
                        self.session
                            .scene()
                            .into_iter()
                            .find(|e| e.visible && e.id.to_string() == id)
                            .and_then(|e| entity_world_bounds(&e))
                    })
                })
                .unwrap_or_else(|| fallback_bounds_from_params(&task.command, &task.params));
            let placement = target_id
                .and_then(|id| self.session.features().iter().find(|f| f.id == id))
                .map(|f| f.placement)
                .unwrap_or_default();
            let mut out = Vec::new();
            push_dimension_handles(
                &mut out,
                &task.command,
                &task.params,
                &rows,
                bounds,
                placement,
                false,
            );
            return out;
        }

        // Priority 3: Selected committed feature.
        let Some(feature) = self.selected_feature() else {
            return Vec::new();
        };
        let Some(entity) = scene
            .iter()
            .find(|e| e.visible && e.id.to_string() == feature.id)
        else {
            return Vec::new();
        };
        let Some((min, max)) = entity_world_bounds(entity) else {
            return Vec::new();
        };
        let selected_edges = self.session.selected_vertical_edges(&feature.id);
        let rows = params::feature_rows_selected(&self.registry, feature, selected_edges);
        let mut out = Vec::new();
        if self.gizmo_mode == GizmoMode::Rotate {
            push_rotate_rings(&mut out, &rows, min, max, true);
            return out;
        }
        if self.gizmo_mode == GizmoMode::Move || feature.occurrence().is_some() {
            push_move_triad(&mut out, &rows, min, max, true);
            return out;
        }
        if let Some(recipe) = feature.recipe.as_ref() {
            push_dimension_handles(
                &mut out,
                &recipe.command,
                &recipe.params,
                &rows,
                (min, max),
                feature.placement,
                true,
            );
        } else {
            push_move_triad(&mut out, &rows, min, max, true);
        }
        self.push_context_direct_handles(&mut out, feature, entity, (min, max));
        out
    }

    fn push_context_direct_handles(
        &self,
        out: &mut Vec<GizmoHandle>,
        feature: &Feature,
        entity: &SceneEntity,
        bounds: (Vec3, Vec3),
    ) {
        let Some(body) = feature.body.as_ref() else {
            return;
        };
        let (min, max) = bounds;

        let selected_body_edges = self.session.selected_body_edges(&feature.id);
        if !selected_body_edges.is_empty() {
            let v_edges = self.session.selected_vertical_edges(&feature.id);
            let mut base = json!({ "id": feature.id });
            if let Some(vertical) = v_edges {
                base["edges"] = json!(vertical);
            } else {
                let edge_ids: Vec<u64> = selected_body_edges
                    .iter()
                    .filter_map(|&idx| body.edges.get(idx).map(|e| e.id.value()))
                    .collect();
                if !edge_ids.is_empty() {
                    base["edge_ids"] = json!(edge_ids);
                }
            }
            if base.get("edges").is_some() || base.get("edge_ids").is_some() {
                let center = Vec3::new(
                    (min.x + max.x) * 0.5,
                    (min.y + max.y) * 0.5,
                    (min.z + max.z) * 0.5,
                );
                let (origin, axis) = selected_body_edges
                    .first()
                    .and_then(|&idx| entity.edges.get(idx))
                    .map(|curve| {
                        let pts = curve.sampled_between();
                        let mid = if pts.len() >= 2 {
                            let a = pts[0];
                            let b = pts[pts.len() - 1];
                            if pts.len() == 2 {
                                Vec3::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5, (a.z + b.z) * 0.5)
                            } else {
                                pts[pts.len() / 2]
                            }
                        } else {
                            Vec3::new(max.x, min.y, center.z)
                        };
                        let tangent = if pts.len() >= 2 {
                            (pts[pts.len() - 1] - pts[0]).normalize()
                        } else {
                            None
                        };
                        let out_vec = mid - center;
                        let radial = match tangent {
                            Some(t_dir) => (out_vec - t_dir * out_vec.dot(t_dir))
                                .normalize()
                                .or_else(|| out_vec.normalize()),
                            None => out_vec.normalize(),
                        }
                        .unwrap_or_else(|| {
                            Vec3::new(1.0, -1.0, 0.0)
                                .normalize()
                                .unwrap_or(Vec3::new(1.0, 0.0, 0.0))
                        });
                        (mid, radial)
                    })
                    .unwrap_or_else(|| {
                        (
                            Vec3::new(max.x, min.y, center.z),
                            Vec3::new(1.0, -1.0, 0.0)
                                .normalize()
                                .unwrap_or(Vec3::new(1.0, 0.0, 0.0)),
                        )
                    });
                let current_radius = feature
                    .fillet
                    .as_ref()
                    .map(|f| f.radius as f32)
                    .unwrap_or(0.0);
                // Edge sub-selection switches viewport intent exclusively to the selected edge(s)
                // rather than mixing body-level dimension/move arrows with edge radius handles.
                out.clear();
                out.push(GizmoHandle {
                    name: "gizmo:edge_radius".to_owned(),
                    label: "Fillet R".to_owned(),
                    origin,
                    axis,
                    scale: 1.0,
                    color: GizmoColor::Modify,
                    row: ParamRow {
                        command: cadio_model::commands::FILLET,
                        key: "fillet_radius".to_owned(),
                        label: "Fillet R".to_owned(),
                        min: 0.05,
                        max: 50.0,
                        value: current_radius,
                        base,
                        value_key: "radius".to_owned(),
                        group: None,
                        choices: None,
                        word: None,
                    },
                    is_session_edit: false,
                    is_context_preview: true,
                    triad: false,
                    is_rotate: false,
                });
                return;
            }
        }

        let selected_faces = self.session.selected_body_faces(&feature.id);
        if self.explicit_face_selected
            && !selected_faces.is_empty()
            && let Some(frame) = self.session.selected_planar_face(None)
            && frame.entity == feature.id
        {
            let all_faces: Vec<&cadio_model::Face> = body
                .shells
                .iter()
                .flat_map(|shell| shell.faces.iter())
                .collect();
            let face_ids: Vec<u64> = selected_faces
                .iter()
                .filter_map(|&idx| all_faces.get(idx).map(|f| f.id.value()))
                .collect();
            if !face_ids.is_empty() {
                let centroid = Vec3::new(
                    frame.centroid.x as f32,
                    frame.centroid.y as f32,
                    frame.centroid.z as f32,
                );
                let normal = Vec3::new(
                    frame.normal.x as f32,
                    frame.normal.y as f32,
                    frame.normal.z as f32,
                )
                .normalize()
                .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
                // Option A: suppress redundant direct `gizmo:face_offset` whenever a parametric
                // dimension arrow already owns the selected face's plane and outward direction.
                let driven_by_parametric = out.iter().any(|h| {
                    !h.is_rotate
                        && !h.triad
                        && h.axis.dot(normal) > 0.85
                        && (h.origin - centroid).dot(normal).abs() < 1.5
                });
                if driven_by_parametric {
                    return;
                }
                out.push(GizmoHandle {
                    name: "gizmo:face_offset".to_owned(),
                    label: "Offset".to_owned(),
                    origin: centroid,
                    axis: normal,
                    scale: 1.0,
                    color: GizmoColor::Modify,
                    row: ParamRow {
                        command: cadio_model::commands::OFFSET_FACES,
                        key: "distance".to_owned(),
                        label: "Offset".to_owned(),
                        min: -500.0,
                        max: 500.0,
                        value: 0.0,
                        base: json!({
                            "id": feature.id,
                            "faces": face_ids,
                        }),
                        value_key: "distance".to_owned(),
                        group: None,
                        choices: None,
                        word: None,
                    },
                    is_session_edit: false,
                    is_context_preview: true,
                    triad: false,
                    is_rotate: false,
                });
            }
        }
    }

    pub fn gpu_gizmo_primitives(
        &self,
        viewport: Viewport,
        tokens: &Tokens,
    ) -> Vec<crate::gpu::GizmoPrimitive> {
        if !viewport_usable(viewport) {
            return Vec::new();
        }
        let handles = self.active_gizmo_handles();
        if handles.is_empty() {
            return Vec::new();
        }
        let camera = self.session.view().camera();
        let active_name = self.gizmo_drag.as_ref().map(|d| d.handle.name.as_str());
        let hovered_name = self
            .gizmo_hover
            .as_deref()
            .or(self.gizmo_badge_hover.as_deref());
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

        for handle in &handles {
            let Some(wpp) = world_per_px_at(camera, viewport, handle.origin) else {
                continue;
            };
            let is_active = active_name == Some(handle.name.as_str());
            let is_hovered = hovered_name == Some(handle.name.as_str());
            let c = handle.color.resolve(tokens);
            let colour = crate::gpu::linear(c.r, c.g, c.b, c.a);

            if handle.is_rotate {
                let sweep = if is_active
                    && let Some(drag) = self.gizmo_drag.as_ref()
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
                        shaft_radius: (if is_active || is_hovered { 2.4 } else { 2.0 }) * wpp,
                        head_length: 15.0 * wpp,
                        head_radius: (if is_active || is_hovered { 6.6 } else { 5.8 }) * wpp,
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
                        shaft_radius: (if is_active || is_hovered { 2.2 } else { 1.8 }) * wpp,
                        head_length: 14.0 * wpp,
                        head_radius: (if is_active || is_hovered { 6.2 } else { 5.4 }) * wpp,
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

    pub(super) fn gizmo_ring_under(
        &self,
        position: Point<Pixels>,
        cx: &gpui_kit::App,
    ) -> Option<GizmoHandle> {
        if self.gizmo_mode != GizmoMode::Rotate {
            return None;
        }
        let (vx, vy) = self.viewport_point(position, cx)?;
        let (width, height) = self.painted.get();
        let viewport = Viewport::new(width, height);
        if !viewport_usable(viewport) {
            return None;
        }
        let screen = Point2::new(vx, vy);
        let camera = self.session.view().camera();
        let handles = self.active_gizmo_handles();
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
                let (Some(p0), Some(p1)) =
                    (camera.project(w0, viewport), camera.project(w1, viewport))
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

    pub(super) fn projected_gizmos(&self, viewport: Viewport) -> Vec<ProjectedGizmo> {
        if !viewport_usable(viewport) {
            return Vec::new();
        }
        let camera = self.session.view().camera();
        self.active_gizmo_handles()
            .into_iter()
            .filter_map(|handle| project_handle(handle, camera, viewport))
            .collect()
    }

    pub(super) fn gizmo_overlays(
        &self,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> Vec<gpui_kit::AnyElement> {
        let (width, height) = self.painted.get();
        if width < 16.0 || height < 16.0 {
            return Vec::new();
        }
        let viewport = Viewport::new(width, height);
        let projected = self.projected_gizmos(viewport);
        if projected.is_empty() {
            return Vec::new();
        }
        let gpu_active = self.gpu.is_some();
        let unit = self.session.unit().as_str();
        let active_name = self.gizmo_drag.as_ref().map(|d| d.handle.name.as_str());
        let hovered_name = self
            .gizmo_hover
            .as_deref()
            .or(self.gizmo_badge_hover.as_deref());
        let mut out = Vec::new();

        for proj in &projected {
            if proj.tip.x < 12.0
                || proj.tip.x > width - 12.0
                || proj.tip.y < 12.0
                || proj.tip.y > height - 12.0
            {
                continue;
            }
            let handle = proj.handle.clone();
            let hover_name = handle.name.clone();
            let is_active = active_name == Some(handle.name.as_str());
            let is_hovered = hovered_name == Some(handle.name.as_str());
            let color = handle.color.resolve(t);
            let knob_size = if handle.triad {
                TRIAD_KNOB_SIZE
            } else {
                KNOB_SIZE
            };
            let show_cpu_triad_dot = handle.triad && !gpu_active;
            let knob_bg = if show_cpu_triad_dot {
                if is_active || is_hovered {
                    lift_color(color, t.on_accent, 0.16)
                } else {
                    color
                }
            } else if is_active || is_hovered {
                Rgba { a: 0.18, ..color }
            } else {
                Rgba { a: 0.0, ..t.card }
            };
            let handle_for_drag = handle.clone();
            let mut knob = div()
                .id(format!("gizmo-tip-{}", handle.name))
                .w(px(knob_size))
                .h(px(knob_size))
                .rounded_full()
                .bg(knob_bg)
                .cursor_pointer()
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.gizmo_hover = Some(hover_name.clone());
                    } else if this.gizmo_hover.as_deref() == Some(hover_name.as_str()) {
                        this.gizmo_hover = None;
                    }
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.begin_gizmo_drag(handle_for_drag.clone(), event.position, window, cx);
                        cx.stop_propagation();
                    }),
                );
            if show_cpu_triad_dot {
                let border = if is_active || is_hovered {
                    t.on_accent
                } else {
                    t.card
                };
                knob = knob
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(border)
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::BOLD)
                    .text_color(t.on_accent)
                    .child(handle.label.clone());
            } else if is_active || is_hovered {
                knob = knob.border_1().border_color(Rgba { a: 0.65, ..color });
            }
            out.push(
                div()
                    .absolute()
                    .left(px(proj.tip.x - knob_size * 0.5))
                    .top(px(proj.tip.y - knob_size * 0.5))
                    .child(named(handle.name.clone(), knob))
                    .into_any_element(),
            );
            let inline_on_handle = self
                .gizmo_inline
                .as_ref()
                .is_some_and(|inline| inline.handle.name == handle.name);
            if gpu_active && !handle.is_rotate && !(is_active || is_hovered || inline_on_handle) {
                let tag_x = (proj.tip.x + proj.screen_dir.x * 14.0 - 4.0)
                    .clamp(8.0, (width - 64.0).max(8.0));
                let tag_y = (proj.tip.y + proj.screen_dir.y * 14.0 - 6.0)
                    .clamp(8.0, (height - 18.0).max(8.0));
                let mut tag = div()
                    .absolute()
                    .left(px(tag_x))
                    .top(px(tag_y))
                    .text_size(px(t.text_micro))
                    .whitespace_nowrap()
                    .font_weight(FontWeight::BOLD)
                    .text_color(if handle.triad { color } else { t.ink })
                    .child(handle.label.clone());
                if !handle.triad {
                    tag = tag
                        .px(px(4.))
                        .py(px(1.))
                        .rounded(px(t.radius_chip))
                        .bg(Rgba { a: 0.78, ..t.card })
                        .border_1()
                        .border_color(color);
                }
                out.push(tag.into_any_element());
            }
        }

        if let Some(inline) = self.gizmo_inline.as_ref()
            && let Some(proj) = projected
                .iter()
                .find(|p| p.handle.name == inline.handle.name)
        {
            let unit_suffix = if inline.handle.is_rotate { "°" } else { unit };
            let handle_color = inline.handle.color.resolve(t);
            let left = (proj.tip.x + 14.0).clamp(8.0, (width - 156.0).max(8.0));
            let top = (proj.tip.y - 14.0).clamp(8.0, (height - 32.0).max(8.0));
            let display_val = if inline.buffer.is_empty() {
                "—".to_owned()
            } else {
                inline.buffer.clone()
            };
            let input_box = div()
                .id("gizmo-inline-input")
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(6.))
                .py(px(3.))
                .rounded(px(t.radius_control))
                .bg(t.card)
                .border_1()
                .border_color(handle_color)
                .shadow_md()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .text_size(px(t.text_micro))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(handle_color)
                        .child(inline.handle.label.clone()),
                )
                .child(
                    div()
                        .min_w(px(44.))
                        .px(px(4.))
                        .py(px(1.))
                        .rounded(px(t.radius_chip))
                        .bg(if inline.pristine {
                            t.accent_soft
                        } else {
                            t.status
                        })
                        .border_1()
                        .border_color(t.accent)
                        .text_size(px(t.text_caption))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if inline.pristine { t.accent_ink } else { t.ink })
                        .whitespace_nowrap()
                        .child(display_val),
                )
                .child(
                    div()
                        .text_size(px(t.text_micro))
                        .text_color(t.muted)
                        .child(unit_suffix),
                );
            out.push(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .child(named("gizmo:inline_input", input_box))
                    .into_any_element(),
            );
        } else if let Some(drag) = self.gizmo_drag.as_ref() {
            if let Some(proj) = projected.iter().find(|p| p.handle.name == drag.handle.name) {
                let delta = clean_zero(drag.current_value - drag.start_value);
                let text = if drag.handle.is_rotate {
                    format!(
                        "{} {:.1}° ({delta:+.1}°)",
                        drag.handle.label,
                        clean_zero(drag.current_value)
                    )
                } else {
                    format!(
                        "{} {:.2} {unit} ({delta:+.2})",
                        drag.handle.label, drag.current_value
                    )
                };
                let left = (proj.tip.x + 14.0).clamp(8.0, (width - 170.0).max(8.0));
                let top = (proj.tip.y - 12.0).clamp(8.0, (height - 28.0).max(8.0));
                out.push(
                    div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .child(named(
                            "gizmo:badge",
                            div()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(t.radius_control))
                                .bg(t.card)
                                .border_1()
                                .border_color(drag.handle.color.resolve(t))
                                .text_size(px(t.text_micro))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(t.ink)
                                .whitespace_nowrap()
                                .child(text),
                        ))
                        .into_any_element(),
                );
            }
        } else if let Some(hover) = hovered_name
            && let Some(proj) = projected.iter().find(|p| p.handle.name == hover)
        {
            let text = if proj.handle.is_rotate {
                format!(
                    "{} {:.1}°",
                    proj.handle.label,
                    clean_zero(proj.handle.row.value)
                )
            } else {
                format!("{} {:.2} {unit}", proj.handle.label, proj.handle.row.value)
            };
            let left = (proj.tip.x + 14.0).clamp(8.0, (width - 150.0).max(8.0));
            let top = (proj.tip.y - 12.0).clamp(8.0, (height - 28.0).max(8.0));
            let badge_handle = proj.handle.clone();
            let badge_hover_name = proj.handle.name.clone();
            out.push(
                div()
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .child(named(
                        "gizmo:badge",
                        div()
                            .id("gizmo-badge")
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(t.radius_control))
                            .bg(t.card)
                            .border_1()
                            .border_color(proj.handle.color.resolve(t))
                            .text_size(px(t.text_micro))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink)
                            .whitespace_nowrap()
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                if *hovered {
                                    this.gizmo_badge_hover = Some(badge_hover_name.clone());
                                } else if this.gizmo_badge_hover.as_deref()
                                    == Some(badge_hover_name.as_str())
                                {
                                    this.gizmo_badge_hover = None;
                                }
                                cx.notify();
                            }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    this.open_gizmo_inline(badge_handle.clone(), window, cx);
                                    cx.stop_propagation();
                                }),
                            )
                            .child(text),
                    ))
                    .into_any_element(),
            );
        }

        out
    }

    pub(super) fn open_gizmo_inline(
        &mut self,
        handle: GizmoHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let buffer = if handle.is_rotate {
            format!("{:.1}", clean_zero(handle.row.value))
        } else if handle.name == "gizmo:edge_radius" && handle.row.value <= 0.0 {
            "1.00".to_owned()
        } else {
            format!("{:.2}", clean_zero(handle.row.value))
        };
        self.gizmo_hover = None;
        self.gizmo_badge_hover = None;
        self.gizmo_drag = None;
        self.typed = None;
        self.focused_param = Some(handle.row.clone());
        self.gizmo_inline = Some(GizmoInlineInput {
            handle,
            buffer,
            pristine: true,
        });
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn gizmo_inline_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => {
                self.gizmo_inline = None;
                cx.notify();
                return;
            }
            "enter" | "return" => {
                self.commit_gizmo_inline(cx);
                cx.notify();
                return;
            }
            "backspace" => {
                if let Some(inline) = self.gizmo_inline.as_mut() {
                    if inline.pristine {
                        inline.buffer.clear();
                        inline.pristine = false;
                    } else {
                        inline.buffer.pop();
                    }
                    cx.notify();
                }
                return;
            }
            _ => {}
        }
        if event.keystroke.modifiers.control
            || event.keystroke.modifiers.platform
            || event.keystroke.modifiers.alt
        {
            return;
        }
        let text = event
            .keystroke
            .key_char
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| (key.len() == 1).then_some(key));
        if let Some(text) = text
            && let Some(inline) = self.gizmo_inline.as_mut()
        {
            for ch in text.chars() {
                if !(ch.is_ascii_digit() || ch == '.' || ch == '-') {
                    continue;
                }
                if inline.pristine {
                    inline.buffer.clear();
                    inline.pristine = false;
                }
                match ch {
                    '0'..='9' => inline.buffer.push(ch),
                    '.' if !inline.buffer.contains('.') => inline.buffer.push('.'),
                    '-' if inline.buffer.is_empty() => inline.buffer.push('-'),
                    _ => {}
                }
            }
            cx.notify();
        }
    }

    pub(super) fn commit_gizmo_inline(&mut self, cx: &mut Context<Self>) {
        let Some(inline) = self.gizmo_inline.take() else {
            return;
        };
        if let Ok(val) = inline.buffer.trim().parse::<f64>()
            && val.is_finite()
        {
            let _ = self.call(
                "ui.gizmo_set",
                json!({
                    "handle": inline.handle.name,
                    "value": val,
                }),
                cx,
            );
        }
        cx.notify();
    }

    pub(super) fn begin_gizmo_drag(
        &mut self,
        handle: GizmoHandle,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((vx, vy)) = self.viewport_point(position, cx) else {
            return;
        };
        let (width, height) = self.painted.get();
        let viewport = Viewport::new(width.max(1.0), height.max(1.0));
        let screen = Point2::new(vx, vy);
        let camera = self.session.view().camera();
        let (start_axis_t, start_rad, prev_rad) = if handle.is_rotate {
            if let Some(rad) =
                ring_plane_angle(camera, viewport, handle.origin, handle.axis, screen)
            {
                (None, Some(rad), Some(rad))
            } else {
                let perim = ring_perimeter_dir(camera, handle.origin, handle.axis);
                let (u, v) = ring_basis(handle.axis);
                let rad = perim.dot(v).atan2(perim.dot(u));
                (None, Some(rad), None)
            }
        } else {
            (
                axis_param_under_screen(camera, viewport, handle.origin, handle.axis, screen),
                None,
                None,
            )
        };
        self.gizmo_inline = None;
        if handle.is_session_edit {
            self.session.begin_edit();
        }
        self.typed = None;
        self.focused_param = Some(handle.row.clone());
        let start_value = handle.row.value;
        self.gizmo_drag = Some(GizmoDrag {
            handle,
            start_screen: screen,
            start_axis_t,
            start_rad,
            prev_rad,
            unwrapped_delta_rad: 0.0,
            start_value,
            current_value: start_value,
            moved: false,
            preview_entity: None,
        });
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn drag_gizmo(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.gizmo_drag.clone() else {
            return;
        };
        let Some((vx, vy)) = self.viewport_point(event.position, cx) else {
            return;
        };
        let (width, height) = self.painted.get();
        let viewport = Viewport::new(width.max(1.0), height.max(1.0));
        let screen = Point2::new(vx, vy);
        let travel = (screen.x - drag.start_screen.x).hypot(screen.y - drag.start_screen.y);
        let moved = drag.moved || travel > CLICK_TRAVEL_PX;
        if !moved {
            return;
        }
        if let Some(active) = self.gizmo_drag.as_mut() {
            active.moved = true;
        }

        let camera = self.session.view().camera();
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
                if let Some(active) = self.gizmo_drag.as_mut() {
                    active.prev_rad = Some(curr);
                    active.unwrapped_delta_rad = next_unwrapped;
                }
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
                        return;
                    }
                } else {
                    return;
                }
            };
            delta_rad.to_degrees()
        } else if let (Some(t0), Some(t1)) = (
            drag.start_axis_t,
            axis_param_under_screen(
                camera,
                viewport,
                drag.handle.origin,
                drag.handle.axis,
                screen,
            ),
        ) {
            t1 - t0
        } else if let Some(proj) = project_handle(drag.handle.clone(), camera, viewport) {
            let d = Point2::new(
                screen.x - drag.start_screen.x,
                screen.y - drag.start_screen.y,
            );
            if proj.ppu > 1e-3 {
                (d.x * proj.screen_dir.x + d.y * proj.screen_dir.y) / proj.ppu
            } else {
                return;
            }
        } else {
            return;
        };

        let raw = drag.start_value + delta_value * drag.handle.scale;
        let step = snap_step(&drag.handle, event.modifiers.shift);
        let next = ((raw / step).round() * step).clamp(drag.handle.row.min, drag.handle.row.max);

        if (next - drag.current_value).abs() <= 1e-4 {
            cx.notify();
            return;
        }

        if drag.handle.is_context_preview {
            let preview = self.evaluate_context_gizmo_preview(&drag.handle, next);
            if let Some(active) = self.gizmo_drag.as_mut() {
                active.current_value = next;
                active.preview_entity = preview;
            }
            cx.notify();
            return;
        }

        if self
            .call(
                drag.handle.row.command,
                drag.handle.row.parameters(next),
                cx,
            )
            .is_ok()
            && let Some(active) = self.gizmo_drag.as_mut()
        {
            active.current_value = next;
        }
        cx.notify();
    }

    fn evaluate_context_gizmo_preview(
        &self,
        handle: &GizmoHandle,
        value: f32,
    ) -> Option<(String, SceneEntity)> {
        let target_id = handle.row.base.get("id").and_then(Value::as_str)?;
        if handle.name == "gizmo:face_offset" && value.abs() <= 1e-6 {
            return None;
        }
        if handle.name == "gizmo:edge_radius" && value <= 1e-4 {
            return None;
        }
        let ui = UiSnapshot {
            agent: crate::agent::AgentState::default(),
            capture: None,
            theme: crate::theme::mode_label(self.dark),
            handles: Vec::new(),
            viewport: None,
            camera: None,
            grid: self.session.view().grid(),
            display: self.session.view().display(),
            text_open: self.text_open,
            text_source: self.text_buffer.clone(),
            bom_open: self.bom_open,
            agent_open: self.agent_open,
            diff_open: self.diff_open,
            measure_open: self.measure_open,
            ..UiSnapshot::default()
        };
        let mut scratch = self.session.clone_document();
        self.registry
            .call(
                handle.row.command,
                handle.row.parameters(value),
                &mut scratch,
                &ui,
            )
            .ok()?;
        let feature = scratch.features().iter().find(|f| f.id == target_id)?;
        let body = feature.body.as_ref()?;
        let preview_id = format!("{TASK_PREVIEW_PREFIX}gizmo");
        let mut entity =
            crate::session::display::entity(body, &preview_id, true, feature.placement);
        entity.emphasis = cadio_viewer::Emphasis::Preselected;
        Some((target_id.to_owned(), entity))
    }

    pub(super) fn end_gizmo_drag(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.gizmo_drag.take() else {
            return;
        };
        if drag.handle.is_session_edit {
            self.session.end_edit();
        }
        if drag.handle.is_context_preview
            && drag.moved
            && (drag.current_value - drag.start_value).abs() > 1e-6
        {
            let _ = self.call(
                drag.handle.row.command,
                drag.handle.row.parameters(drag.current_value),
                cx,
            );
        }
        self.refresh_task_preview();
        let up_travel = self.viewport_point(position, cx).map_or(0.0, |(vx, vy)| {
            (vx - drag.start_screen.x).hypot(vy - drag.start_screen.y)
        });
        if !drag.moved && up_travel <= CLICK_TRAVEL_PX {
            self.open_gizmo_inline(drag.handle, window, cx);
            return;
        }
        cx.notify();
    }

    pub(super) fn apply_gizmo_drag_command(
        &mut self,
        params: &Value,
        cx: &mut gpui_kit::App,
    ) -> Result<Value, crate::session::CommandError> {
        let handle_name = params
            .get("handle")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                crate::session::CommandError::InvalidParams("missing field `handle`".to_owned())
            })?;
        let delta = params.get("delta").and_then(Value::as_f64).ok_or_else(|| {
            crate::session::CommandError::InvalidParams("missing field `delta`".to_owned())
        })?;
        if !delta.is_finite() {
            return Err(crate::session::CommandError::InvalidParams(
                "`delta` must be finite".to_owned(),
            ));
        }
        let snap = params.get("snap").and_then(Value::as_bool).unwrap_or(false);
        let handles = self.active_gizmo_handles();
        let Some(handle) = handles.into_iter().find(|h| h.name == handle_name) else {
            return Err(crate::session::CommandError::Refused(format!(
                "no active gizmo handle is named `{handle_name}`"
            )));
        };
        let mut next = handle.row.value + (delta as f32) * handle.scale;
        if snap {
            next = if handle.is_rotate {
                (next / 15.0).round() * 15.0
            } else {
                next.round()
            };
        }
        next = next.clamp(handle.row.min, handle.row.max);
        let skip_zero_offset = handle.name == "gizmo:face_offset" && next.abs() <= 1e-6;
        if !skip_zero_offset {
            if handle.is_session_edit {
                self.session.begin_edit();
            }
            let res = self.call(handle.row.command, handle.row.parameters(next), cx);
            if handle.is_session_edit {
                self.session.end_edit();
            }
            res?;
        }
        self.gizmo_inline = None;
        self.refresh_task_preview();
        Ok(json!({
            "handle": handle.name,
            "applied": true,
            "value": f64::from(next),
        }))
    }

    pub(super) fn apply_gizmo_set_command(
        &mut self,
        params: &Value,
        cx: &mut gpui_kit::App,
    ) -> Result<Value, crate::session::CommandError> {
        let handle_name = params
            .get("handle")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                crate::session::CommandError::InvalidParams("missing field `handle`".to_owned())
            })?;
        if handle_name.trim().is_empty() {
            return Err(crate::session::CommandError::InvalidParams(
                "`handle` must name an active gizmo handle".to_owned(),
            ));
        }
        let value = params.get("value").and_then(Value::as_f64).ok_or_else(|| {
            crate::session::CommandError::InvalidParams("missing field `value`".to_owned())
        })?;
        if !value.is_finite() {
            return Err(crate::session::CommandError::InvalidParams(
                "`value` must be a finite number".to_owned(),
            ));
        }
        let handles = self.active_gizmo_handles();
        let Some(handle) = handles.into_iter().find(|h| h.name == handle_name) else {
            return Err(crate::session::CommandError::Refused(format!(
                "no active gizmo handle is named `{handle_name}`"
            )));
        };
        let next = (value as f32).clamp(handle.row.min, handle.row.max);
        let skip_zero_offset = handle.name == "gizmo:face_offset" && next.abs() <= 1e-6;
        if !skip_zero_offset && (!handle.is_session_edit || (next - handle.row.value).abs() > 1e-6)
        {
            if handle.is_session_edit {
                self.session.begin_edit();
            }
            let res = self.call(handle.row.command, handle.row.parameters(next), cx);
            if handle.is_session_edit {
                self.session.end_edit();
            }
            res?;
        }
        self.gizmo_inline = None;
        self.refresh_task_preview();
        Ok(json!({
            "handle": handle.name,
            "applied": true,
            "value": f64::from(next),
        }))
    }
}
