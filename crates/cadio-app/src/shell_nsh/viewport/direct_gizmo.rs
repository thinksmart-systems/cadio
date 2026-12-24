//! Swiss / Orthographic Industrial on-canvas direct manipulation for faces and edges.
//!
//! - Selecting a planar face spawns a Signal Vermilion (`theme::nsh::accent`) normal
//!   push/pull drag arrow + 45° technical leader line terminating in a `0px` solid
//!   vermilion live dimension tag (`+3.00 ↔`) and adjacent `0px` source provenance sub-tag
//!   (`file.rs:line` or `LOCKED · file.rs:line`).
//! - Selecting an edge spawns a bidirectional Signal Vermilion drag handle
//!   (`← Chamfer | Fillet →`, inward = chamfer, outward = fillet) + 45° leader line +
//!   live radius/distance tag (`R 6.00 ↔` / `C 2.50 ↔`).
//! - Dragging previews on a scratch `Session` with zero undo churn; releasing commits
//!   exactly one atomic undo step and rewrites the owning `.rs` numeric literal when
//!   AST-writable, or appends a downstream feature and reports locked provenance explicitly
//!   for `FormulaLocked` / `LoopLocked` targets without corrupting hand-authored control flow.

use cadio_design::AstOwnership;
use cadio_model::Point3;
use cadio_viewer::{CameraState, PickKind, Point2, SceneEntity, Vec3, Viewport};
use nsh_core::{PointerEvents, prelude::*};
use serde_json::{Value, json};

use super::super::{Shared, state::Workbench};
use crate::{
    gpu, manipulator as m,
    session::{CommandError, Feature, Placement, Session},
};

const FACE_ARROW_PX: f32 = 58.0;
const EDGE_ARROW_PX: f32 = 48.0;
const HUB_PX: f32 = 4.2;
const HIT_PX: f32 = 13.0;
const LEADER_DIAG_PX: f32 = 34.0;
const LEADER_SHOULDER_PX: f32 = 14.0;
const TAG_PAD_X_PX: f32 = 7.0;
const TAG_HEIGHT_PX: f32 = 22.0;
const TAG_MARGIN_PX: f32 = 10.0;
const ANCHOR_TICK_HALF_PX: f32 = 2.0;
const COARSE_STEP: f64 = 1.0;
const FINE_STEP: f64 = 0.05;
const MIN_BLEND_DIM: f64 = 0.05;
const MAX_BLEND_DIM: f64 = 50.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::shell_nsh) struct SourceProvenance {
    pub file: String,
    pub line: usize,
    pub locked_reason: Option<String>,
}

impl SourceProvenance {
    pub(in crate::shell_nsh) fn badge_label(&self) -> String {
        if self.locked_reason.is_some() {
            format!("LOCKED · {}:{}", self.file, self.line)
        } else {
            format!("{}:{}", self.file, self.line)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct ParamOwner {
    pub key: &'static str,
    pub base_value: f64,
    pub scale: f64,
    pub writable: bool,
    pub locked_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) enum DirectKind {
    FacePushPull {
        feature_id: String,
        face_ids: Vec<u64>,
        origin: Vec3,
        normal: Vec3,
        param_owner: Option<ParamOwner>,
        unit_label: &'static str,
    },
    EdgeBlend {
        feature_id: String,
        edge_ids: Vec<u64>,
        vertical_edges: Option<Vec<usize>>,
        origin: Vec3,
        axis: Vec3,
        current_radius: f64,
        existing_fillet_edges: Option<Vec<usize>>,
        unit_label: &'static str,
    },
    Callout {
        origin: Vec3,
        label: String,
        normal: Option<Vec3>,
    },
}

impl DirectKind {
    pub(in crate::shell_nsh) fn origin(&self) -> Vec3 {
        match self {
            Self::FacePushPull { origin, .. }
            | Self::EdgeBlend { origin, .. }
            | Self::Callout { origin, .. } => *origin,
        }
    }

    pub(in crate::shell_nsh) fn axis(&self) -> Vec3 {
        match self {
            Self::FacePushPull { normal, .. } => *normal,
            Self::EdgeBlend { axis, .. } => *axis,
            Self::Callout { normal, .. } => normal.unwrap_or(Vec3::new(0.0, 0.0, 1.0)),
        }
    }

    pub(in crate::shell_nsh) fn is_edge(&self) -> bool {
        matches!(self, Self::EdgeBlend { .. })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct ActiveDirectTarget {
    pub kind: DirectKind,
    pub delta: f64,
    pub provenance: Option<SourceProvenance>,
}

#[derive(Clone, Debug)]
pub(in crate::shell_nsh) struct DirectDrag {
    pub target: ActiveDirectTarget,
    pub start_screen: Point2,
    pub start_axis_t: Option<f32>,
    pub current_delta: f64,
    pub moved: bool,
    pub dragged_from_tag: bool,
    pub revision: u64,
    pub error: Option<CommandError>,
}

#[derive(Default)]
pub(in crate::shell_nsh) struct DirectGizmoState {
    pub drag: Option<DirectDrag>,
    pub hover: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct DirectLeaderGeometry {
    pub anchor: Point2,
    pub elbow: Point2,
    pub shoulder_end: Point2,
    pub tag_pos: Point2,
    pub tag_size: [f32; 2],
    pub sub_tag_size: Option<[f32; 2]>,
    pub label: String,
    pub sub_label: Option<String>,
    pub locked: bool,
}

impl DirectLeaderGeometry {
    pub(in crate::shell_nsh) fn total_width(&self) -> f32 {
        self.tag_size[0] + self.sub_tag_size.map_or(0.0, |s| s[0])
    }

    pub(in crate::shell_nsh) fn contains_tag(&self, screen: Point2) -> bool {
        screen.x >= self.tag_pos.x
            && screen.x <= self.tag_pos.x + self.total_width()
            && screen.y >= self.tag_pos.y
            && screen.y <= self.tag_pos.y + self.tag_size[1]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::shell_nsh) struct DirectCommandPlan {
    pub command: &'static str,
    pub params: Value,
    pub status_note: Option<String>,
}

fn clean_zero_f64(v: f64) -> f64 {
    if v.abs() < 1e-4 { 0.0 } else { v }
}

pub(super) fn source_file_name(session: &Session) -> String {
    let raw = super::super::controls::display_document_name(session);
    let stem = raw.trim();
    let stem = if stem.is_empty() { "design" } else { stem };
    if stem.ends_with(".rs") {
        stem.to_owned()
    } else {
        format!("{stem}.rs")
    }
}

fn provenance_from_ownership(session: &Session, owner: &AstOwnership) -> SourceProvenance {
    let file = source_file_name(session);
    match owner {
        AstOwnership::DirectLiteral { line, .. } => SourceProvenance {
            file,
            line: *line,
            locked_reason: None,
        },
        AstOwnership::SingleVar { def_line, .. } => SourceProvenance {
            file,
            line: *def_line,
            locked_reason: None,
        },
        AstOwnership::FormulaLocked { expr, line, .. } => SourceProvenance {
            file,
            line: *line,
            locked_reason: Some(format!("Formula-locked (`{expr}` at L{line})")),
        },
        AstOwnership::LoopLocked {
            loop_line, expr, ..
        } => SourceProvenance {
            file,
            line: *loop_line,
            locked_reason: Some(format!("Loop-locked (`{expr}` at L{loop_line})")),
        },
    }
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

fn plane_axes(session: &Session, plane_word: Option<&str>) -> Option<(Vec3, Vec3, Vec3)> {
    let plane = session.resolve_plane_frame(plane_word)?;
    let u = plane.x_axis;
    let v = plane.y_axis();
    let n = plane.normal;
    Some((
        Vec3::new(u.x as f32, u.y as f32, u.z as f32),
        Vec3::new(v.x as f32, v.y as f32, v.z as f32),
        Vec3::new(n.x as f32, n.y as f32, n.z as f32),
    ))
}

fn resolve_face_param_owner(
    session: &Session,
    feature: &Feature,
    face_id: u64,
    normal: Vec3,
) -> (Option<ParamOwner>, Option<SourceProvenance>) {
    let Some(recipe) = feature.recipe.as_ref() else {
        return (None, None);
    };
    // Generated chamfer bevel faces must never be misclassified as original primitive supports.
    if recipe.is_generated_bevel_face(face_id) {
        return (None, None);
    }
    let plane = recipe.params.get("plane").and_then(Value::as_str);
    let Some((local_u, local_v, local_n)) = plane_axes(session, plane) else {
        return (None, None);
    };
    let world_u = place_dir(feature.placement, local_u);
    let world_v = place_dir(feature.placement, local_v);
    let world_n = place_dir(feature.placement, local_n);

    const AXIS_ALIGN_DOT: f32 = 0.999;
    let mapped: Option<(&'static str, f64)> = match recipe.command.as_str() {
        cadio_model::commands::CREATE_BODY => {
            if normal.dot(world_n) > AXIS_ALIGN_DOT {
                Some(("above", 1.0))
            } else if normal.dot(world_n) < -AXIS_ALIGN_DOT {
                Some(("below", 1.0))
            } else if normal.dot(world_u).abs() > AXIS_ALIGN_DOT {
                Some(("width", 2.0))
            } else if normal.dot(world_v).abs() > AXIS_ALIGN_DOT {
                Some(("height", 2.0))
            } else {
                None
            }
        }
        "doc.create_cylinder" => {
            if normal.dot(world_n).abs() > AXIS_ALIGN_DOT {
                Some(("height", 2.0))
            } else {
                None
            }
        }
        cadio_model::commands::CREATE_PROFILE => {
            if normal.dot(world_n) > AXIS_ALIGN_DOT {
                Some(("above", 1.0))
            } else if normal.dot(world_n) < -AXIS_ALIGN_DOT {
                Some(("below", 1.0))
            } else {
                None
            }
        }
        _ => None,
    };

    let Some((key, scale)) = mapped else {
        return (None, None);
    };
    let ast_owner = session
        .ast_ownership_for_feature_param(&feature.id, key)
        .map(|(_, o)| o);
    let base_value = ast_owner
        .map(AstOwnership::value)
        .or_else(|| recipe.params.get(key).and_then(Value::as_f64))
        .filter(|v| v.is_finite());
    let Some(base_value) = base_value else {
        return (None, None);
    };

    let (writable, provenance, locked_reason) = match ast_owner {
        Some(owner) => {
            let prov = provenance_from_ownership(session, owner);
            let reason = prov.locked_reason.clone();
            (owner.is_writable(), Some(prov), reason)
        }
        None => (true, None, None),
    };

    (
        Some(ParamOwner {
            key,
            base_value,
            scale,
            writable,
            locked_reason,
        }),
        provenance,
    )
}

pub(super) fn entity_bounds(entity: &SceneEntity) -> Option<(Vec3, Vec3)> {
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

pub(super) fn edge_anchor_and_axis(entity: &SceneEntity, edge_index: usize) -> (Vec3, Vec3) {
    let (min, max) =
        entity_bounds(entity).unwrap_or((Vec3::new(-5.0, -5.0, -5.0), Vec3::new(5.0, 5.0, 5.0)));
    let center = Vec3::new(
        (min.x + max.x) * 0.5,
        (min.y + max.y) * 0.5,
        (min.z + max.z) * 0.5,
    );
    let fallback_axis = Vec3::new(1.0, -1.0, 0.0)
        .normalize()
        .unwrap_or(Vec3::new(1.0, 0.0, 0.0));
    let Some(curve) = entity.edges.get(edge_index) else {
        return (Vec3::new(max.x, min.y, center.z), fallback_axis);
    };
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
    .unwrap_or(fallback_axis);
    (mid, radial)
}

/// Compute the effective fillet radius for an outward (`delta > 0`) edge drag,
/// starting from the existing legacy fillet radius when editing a vertical edge.
pub(in crate::shell_nsh) fn effective_edge_fillet_radius(
    current_radius: f64,
    has_vertical_edges: bool,
    delta: f64,
) -> f64 {
    let base = if has_vertical_edges && current_radius > 0.0 {
        current_radius
    } else {
        0.0
    };
    (base + delta).clamp(MIN_BLEND_DIM, MAX_BLEND_DIM)
}

/// Format the Swiss engineering readout tag for direct face push/pull or edge fillet/chamfer.
pub(in crate::shell_nsh) fn tag_label(target: &ActiveDirectTarget) -> String {
    let delta = clean_zero_f64(target.delta);
    match &target.kind {
        DirectKind::FacePushPull { .. } => {
            if delta == 0.0 {
                "+0.00 ↔".to_owned()
            } else {
                format!("{delta:+.2} ↔")
            }
        }
        DirectKind::EdgeBlend {
            current_radius,
            vertical_edges,
            ..
        } => {
            let has_vertical = vertical_edges.as_ref().is_some_and(|v| !v.is_empty());
            if delta > 0.0 {
                let r = effective_edge_fillet_radius(*current_radius, has_vertical, delta);
                format!("R {r:.2} ↔")
            } else if delta < 0.0 {
                format!("C {:.2} ↔", delta.abs())
            } else if has_vertical && *current_radius > 0.0 {
                format!("R {current_radius:.2} ↔")
            } else {
                "← Chamfer | Fillet →".to_owned()
            }
        }
        DirectKind::Callout { label, .. } => label.clone(),
    }
}

/// Resolve the active on-canvas direct manipulation target (planar face or edge) if any.
pub(in crate::shell_nsh) fn active_target(wb: &Workbench) -> Option<ActiveDirectTarget> {
    if wb.sketch_open()
        || wb.picker
        || wb.drawing().is_open()
        || wb.previewed_task().is_some()
        || wb.task.is_some()
        || wb.gizmo().mode != m::GizmoMode::Dimension
    {
        return None;
    }
    let session = wb.session();
    if session.pending().is_some() {
        return None;
    }
    if let Some(drag) = wb.gizmo().direct.drag.as_ref() {
        let mut t = drag.target.clone();
        t.delta = drag.current_delta;
        return Some(t);
    }
    if super::joint_gizmo::active_joint(wb).is_some() {
        return None;
    }

    let picks = session.view().selection().picks();
    if picks.is_empty() {
        return None;
    }
    let ids = session.selected_feature_ids();
    let [id] = ids.as_slice() else {
        return None;
    };
    let feature = session.document_feature(id)?;
    if feature.occurrence().is_some() {
        return wb
            .focus_mode()
            .then(|| super::direct_callout::callout_target(session, feature, picks))
            .flatten();
    }
    let body = feature.body.as_ref()?;
    let unit_label = session.unit().as_str();

    if picks.iter().all(|p| p.kind == PickKind::Edge) {
        let selected_edges = session.selected_body_edges(&feature.id);
        if selected_edges.is_empty() {
            return None;
        }
        let edge_ids: Vec<u64> = selected_edges
            .iter()
            .filter_map(|&idx| body.edges.get(idx).map(|e| e.id.value()))
            .collect();
        if edge_ids.is_empty() {
            return None;
        }
        let scene = session.scene();
        let entity = scene
            .iter()
            .find(|e| e.visible && e.id.to_string() == feature.id)?;
        let (origin, axis) = edge_anchor_and_axis(entity, selected_edges[0]);
        let vertical_edges = session
            .selected_vertical_edges(&feature.id)
            .filter(|v| v.len() == selected_edges.len());
        let current_radius = feature.fillet.as_ref().map_or(0.0, |f| f.radius);
        let existing_fillet_edges = feature.fillet.as_ref().and_then(|f| f.edges.clone());
        let provenance = session
            .ast_ownership_for_feature_param(&feature.id, "radius")
            .filter(|(idx, _)| {
                session
                    .program()
                    .get(*idx)
                    .is_some_and(|r| r.command == cadio_model::commands::FILLET)
            })
            .or_else(|| {
                session
                    .ast_ownership_for_feature_param(&feature.id, "distance")
                    .filter(|(idx, _)| {
                        session
                            .program()
                            .get(*idx)
                            .is_some_and(|r| r.command == cadio_model::commands::CHAMFER)
                    })
            })
            .map(|(_, owner)| provenance_from_ownership(session, owner));
        return Some(ActiveDirectTarget {
            kind: DirectKind::EdgeBlend {
                feature_id: feature.id.clone(),
                edge_ids,
                vertical_edges,
                origin,
                axis,
                current_radius,
                existing_fillet_edges,
                unit_label,
            },
            delta: 0.0,
            provenance,
        });
    }

    if picks.iter().all(|p| p.kind == PickKind::Face) {
        let selected_faces = session.selected_body_faces(&feature.id);
        let first = *selected_faces.first()?;
        let Some(frame) = session.selected_planar_face(Some((&feature.id, first))) else {
            return wb
                .focus_mode()
                .then(|| super::direct_callout::callout_target(session, feature, picks))
                .flatten();
        };
        let all_faces: Vec<&cadio_model::Face> = body
            .shells
            .iter()
            .flat_map(|shell| shell.faces.iter())
            .collect();
        let face_ids: Vec<u64> = selected_faces
            .iter()
            .filter_map(|&idx| all_faces.get(idx).map(|f| f.id.value()))
            .collect();
        if face_ids.is_empty() {
            return None;
        }
        let origin = Vec3::new(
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
        let (param_owner, provenance) = if selected_faces.len() == 1 {
            resolve_face_param_owner(session, feature, face_ids[0], normal)
        } else {
            (None, None)
        };
        return Some(ActiveDirectTarget {
            kind: DirectKind::FacePushPull {
                feature_id: feature.id.clone(),
                face_ids,
                origin,
                normal,
                param_owner,
                unit_label,
            },
            delta: 0.0,
            provenance,
        });
    }

    None
}

/// Resolve the exact CAD command (or `.rs` AST rewrite) for a direct drag delta.
pub(in crate::shell_nsh) fn resolve_command(
    session: &Session,
    target: &ActiveDirectTarget,
    delta: f64,
) -> Result<DirectCommandPlan, String> {
    if !delta.is_finite() {
        return Err("Direct manipulation value must be finite".into());
    }
    match &target.kind {
        DirectKind::FacePushPull {
            feature_id,
            face_ids,
            param_owner,
            ..
        } => {
            if let Some(owner) = param_owner {
                let next_val = clean_zero_f64(owner.base_value + delta * owner.scale);
                if owner.writable {
                    if let Some(source) = session.authored_rust_source()
                        && let Some((_, ast_owner)) =
                            session.ast_ownership_for_feature_param(feature_id, owner.key)
                    {
                        if ast_owner.is_writable() {
                            let next_source =
                                cadio_design::rewrite_ast_binding(source, ast_owner, next_val)
                                    .map_err(|e| e.to_string())?;
                            return Ok(DirectCommandPlan {
                                command: "doc.apply_rust_dsl",
                                params: json!({ "source": next_source }),
                                status_note: None,
                            });
                        }
                    } else if session.authored_rust_source().is_none() {
                        let row = crate::session::params::ParamRow {
                            command: "doc.set_params",
                            key: owner.key.to_owned(),
                            label: owner.key.to_owned(),
                            min: -500.0,
                            max: 500.0,
                            value: owner.base_value as f32,
                            base: json!({ "id": feature_id }),
                            value_key: owner.key.to_owned(),
                            group: Some("params"),
                            choices: None,
                            word: None,
                        };
                        let (command, params) =
                            crate::dimension_edit::resolve(session, &row, next_val as f32)?;
                        return Ok(DirectCommandPlan {
                            command,
                            params,
                            status_note: None,
                        });
                    }
                } else {
                    let note = owner.locked_reason.as_deref().map_or_else(
                        || {
                            "Read-only source parameter: edit in Parameters or Rust source"
                                .to_owned()
                        },
                        |r| format!("{r}: edit the driving parameter in Parameters or Rust source"),
                    );
                    return Err(note);
                }
            }
            if session.authored_rust_source().is_some() {
                return Err(
                    "Authored Rust source is read-only for direct face offsets: edit in Rust source"
                        .into(),
                );
            }
            Ok(DirectCommandPlan {
                command: cadio_model::commands::OFFSET_FACES,
                params: json!({
                    "id": feature_id,
                    "faces": face_ids,
                    "distance": delta,
                }),
                status_note: None,
            })
        }
        DirectKind::EdgeBlend {
            feature_id,
            edge_ids,
            vertical_edges,
            current_radius,
            existing_fillet_edges,
            ..
        } => {
            if delta > 0.0 {
                let has_vertical = vertical_edges.as_ref().is_some_and(|v| !v.is_empty());
                let radius = effective_edge_fillet_radius(*current_radius, has_vertical, delta);
                if let Some(source) = session.authored_rust_source() {
                    if has_vertical
                        && *current_radius > 0.0
                        && let Some((rec_idx, ast_owner)) =
                            session.ast_ownership_for_feature_param(feature_id, "radius")
                        && session
                            .program()
                            .get(rec_idx)
                            .is_some_and(|r| r.command == cadio_model::commands::FILLET)
                        && ast_owner.is_writable()
                    {
                        let next_source =
                            cadio_design::rewrite_ast_binding(source, ast_owner, radius)
                                .map_err(|e| e.to_string())?;
                        return Ok(DirectCommandPlan {
                            command: "doc.apply_rust_dsl",
                            params: json!({ "source": next_source }),
                            status_note: None,
                        });
                    }
                    return Err(
                        "Authored Rust source is read-only for direct edge fillets: add or edit .fillet() in Rust source"
                            .into(),
                    );
                }
                let mut params = json!({
                    "id": feature_id,
                    "radius": radius,
                });
                if has_vertical && *current_radius > 0.0 {
                    // Preserve the existing legacy fillet's stock-edge selection rather than
                    // passing post-fillet boundary edge indices (which outnumber stock corners).
                    if let Some(edges) = existing_fillet_edges {
                        params["edges"] = json!(edges);
                    }
                } else if let Some(v) = vertical_edges.as_ref().filter(|v| !v.is_empty()) {
                    params["edges"] = json!(v);
                } else {
                    params["edge_ids"] = json!(edge_ids);
                }
                Ok(DirectCommandPlan {
                    command: cadio_model::commands::FILLET,
                    params,
                    status_note: None,
                })
            } else {
                let distance = delta.abs().clamp(MIN_BLEND_DIM, MAX_BLEND_DIM);
                if let Some(source) = session.authored_rust_source() {
                    if let Some((rec_idx, ast_owner)) =
                        session.ast_ownership_for_feature_param(feature_id, "distance")
                        && session
                            .program()
                            .get(rec_idx)
                            .is_some_and(|r| r.command == cadio_model::commands::CHAMFER)
                        && ast_owner.is_writable()
                    {
                        let next_source =
                            cadio_design::rewrite_ast_binding(source, ast_owner, distance)
                                .map_err(|e| e.to_string())?;
                        return Ok(DirectCommandPlan {
                            command: "doc.apply_rust_dsl",
                            params: json!({ "source": next_source }),
                            status_note: None,
                        });
                    }
                    return Err(
                        "Authored Rust source is read-only for direct edge chamfers: add or edit .chamfer() in Rust source"
                            .into(),
                    );
                }
                Ok(DirectCommandPlan {
                    command: cadio_model::commands::CHAMFER,
                    params: json!({
                        "id": feature_id,
                        "edge_ids": edge_ids,
                        "distance": distance,
                    }),
                    status_note: None,
                })
            }
        }
        DirectKind::Callout { .. } => Err("Callout tag is read-only".into()),
    }
}

/// Emit 3D GPU gizmo primitives for the active face/edge direct manipulation handle.
pub(in crate::shell_nsh) fn primitives(wb: &Workbench) -> Vec<gpu::GizmoPrimitive> {
    let Some(target) = active_target(wb) else {
        return Vec::new();
    };
    let view = wb.session().view();
    let cam = view.camera();
    let vp = view.viewport();
    let origin = target.kind.origin();
    let axis = target.kind.axis();
    let Some(wpp) = m::world_per_px_at(cam, vp, origin) else {
        return Vec::new();
    };
    let accent = crate::theme::tokens(wb.dark).accent;
    let colour = gpu::linear(accent.r, accent.g, accent.b, 1.0);
    let active = wb.gizmo().direct.drag.is_some();
    let hovered = wb.gizmo().direct.hover;
    let center = [origin.x, origin.y, origin.z];
    let dir = [axis.x, axis.y, axis.z];
    let shaft_radius = (if active || hovered { 2.5 } else { 2.0 }) * wpp;
    let head_radius = (if active || hovered { 6.4 } else { 5.6 }) * wpp;
    let head_length = 14.0 * wpp;

    let mut out = vec![gpu::GizmoPrimitive {
        kind: gpu::GizmoMeshKind::Hub {
            center,
            radius: HUB_PX * wpp,
        },
        colour,
        active,
        hovered,
    }];

    match target.kind {
        DirectKind::FacePushPull { .. } => {
            out.push(gpu::GizmoPrimitive {
                kind: gpu::GizmoMeshKind::Arrow {
                    origin: center,
                    axis: dir,
                    length: FACE_ARROW_PX * wpp,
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
        DirectKind::EdgeBlend { .. } => {
            let length = EDGE_ARROW_PX * wpp;
            for sign in [1.0_f32, -1.0_f32] {
                out.push(gpu::GizmoPrimitive {
                    kind: gpu::GizmoMeshKind::Arrow {
                        origin: center,
                        axis: [dir[0] * sign, dir[1] * sign, dir[2] * sign],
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
        DirectKind::Callout {
            normal: Some(_), ..
        } => {
            out.push(gpu::GizmoPrimitive {
                kind: gpu::GizmoMeshKind::Arrow {
                    origin: center,
                    axis: dir,
                    length: FACE_ARROW_PX * wpp,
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
        DirectKind::Callout { normal: None, .. } => return Vec::new(),
    }
    out
}

/// Software fallback canvas painter for the 3D direct manipulation gizmo.
pub(in crate::shell_nsh) fn paint_software(mut p: Painter, wb: &Workbench) -> Painter {
    let Some(target) = active_target(wb) else {
        return p;
    };
    let view = wb.session().view();
    let cam = view.camera();
    let vp = view.viewport();
    let origin = target.kind.origin();
    let axis = target.kind.axis();
    let Some(wpp) = m::world_per_px_at(cam, vp, origin) else {
        return p;
    };
    let t = crate::theme::tokens(wb.dark);
    let accent = color!(t, accent);
    let active = wb.gizmo().direct.drag.is_some();
    let hovered = wb.gizmo().direct.hover;
    let line_width = if active || hovered { 3.0 } else { 2.0 };
    let (a_world, b_world) = match target.kind {
        DirectKind::FacePushPull { .. } => (origin, origin + axis * (FACE_ARROW_PX * wpp)),
        DirectKind::EdgeBlend { .. } => {
            let len = EDGE_ARROW_PX * wpp;
            (origin - axis * len, origin + axis * len)
        }
        DirectKind::Callout { .. } => return p,
    };
    if let (Some(a), Some(b)) = (cam.project(a_world, vp), cam.project(b_world, vp)) {
        p = p
            .begin_path()
            .stroke_color(accent)
            .line_width(line_width)
            .move_to(a.screen.x, a.screen.y)
            .line_to(b.screen.x, b.screen.y)
            .stroke();
    }
    p
}

/// Compute the 45° technical leader line and `0px` engineering tag layout in viewport coordinates.
pub(in crate::shell_nsh) fn leader_geometry(
    target: &ActiveDirectTarget,
    cam: &CameraState,
    vp: Viewport,
    text_ui: f32,
    text_micro: f32,
) -> Option<DirectLeaderGeometry> {
    if !m::viewport_usable(vp) {
        return None;
    }
    let origin = target.kind.origin();
    let axis = target.kind.axis();
    let wpp = m::world_per_px_at(cam, vp, origin)?;
    let tip_dist = if target.kind.is_edge() {
        EDGE_ARROW_PX * wpp
    } else {
        FACE_ARROW_PX * wpp
    };
    let anchor_world = origin + axis * tip_dist;
    let anchor = cam
        .project(anchor_world, vp)
        .or_else(|| cam.project(origin, vp))?
        .screen;
    if !anchor.x.is_finite() || !anchor.y.is_finite() {
        return None;
    }

    let label = tag_label(target);
    let tag_w = (label.chars().count() as f32 * text_ui * 0.64 + TAG_PAD_X_PX * 2.0).ceil();
    let tag_h = TAG_HEIGHT_PX;
    let sub_label = target
        .provenance
        .as_ref()
        .map(SourceProvenance::badge_label);
    let locked = target
        .provenance
        .as_ref()
        .is_some_and(|p| p.locked_reason.is_some());
    let sub_tag_size = sub_label.as_ref().map(|s| {
        let w = (s.chars().count() as f32 * text_micro * 0.66 + TAG_PAD_X_PX * 2.0).ceil();
        [w, tag_h]
    });
    let total_w = tag_w + sub_tag_size.map_or(0.0, |s| s[0]);

    let go_right = anchor.x + LEADER_DIAG_PX + LEADER_SHOULDER_PX + total_w + TAG_MARGIN_PX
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
        shoulder_end.x - total_w
    };
    let max_tag_x = (vp.width - total_w - TAG_MARGIN_PX).max(TAG_MARGIN_PX);
    let max_tag_y = (vp.height - tag_h - TAG_MARGIN_PX).max(TAG_MARGIN_PX);
    let tag_pos = Point2::new(
        raw_tag_x.clamp(TAG_MARGIN_PX, max_tag_x),
        (shoulder_end.y - tag_h * 0.5).clamp(TAG_MARGIN_PX, max_tag_y),
    );

    Some(DirectLeaderGeometry {
        anchor,
        elbow,
        shoulder_end,
        tag_pos,
        tag_size: [tag_w, tag_h],
        sub_tag_size,
        label,
        sub_label,
        locked,
    })
}

/// Paint the crisp 1px hairline 45° technical leader line and anchor tick in Signal Vermilion.
pub(in crate::shell_nsh) fn paint_leader(
    p: Painter,
    leader: &DirectLeaderGeometry,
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

/// True when either the joint gizmo or direct face/edge gizmo has an active 45° leader line.
pub(in crate::shell_nsh) fn has_active_leader(wb: &Workbench) -> bool {
    super::joint_gizmo::active_joint(wb).is_some() || active_target(wb).is_some()
}

/// Paint any active 45° technical leader lines for joint and direct face/edge gizmos.
pub(in crate::shell_nsh) fn paint_all_leaders(
    mut p: Painter,
    wb: &Workbench,
    vp: Viewport,
    is_dark: bool,
) -> Painter {
    let t = crate::theme::tokens(is_dark);
    let cam = wb.session().view().camera();
    if let Some(joint) = super::joint_gizmo::active_joint(wb)
        && let Some(leader) = super::joint_gizmo::leader_geometry(&joint, cam, vp, t.text_ui)
    {
        p = super::joint_gizmo::paint_leader(p, &leader, is_dark);
    }
    if let Some(target) = active_target(wb)
        && let Some(leader) = leader_geometry(&target, cam, vp, t.text_ui, t.text_micro)
    {
        p = paint_leader(p, &leader, is_dark);
    }
    p
}

/// Render the `0px` sharp solid Signal Vermilion direct manipulation tag + adjacent provenance sub-tag.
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
        let target = active_target(&wb)?;
        let vp = if size[0] > 0.0 && size[1] > 0.0 {
            Viewport::new(size[0], size[1])
        } else {
            wb.session().view().viewport()
        };
        let t = crate::theme::tokens(wb.dark);
        let geom = leader_geometry(
            &target,
            wb.session().view().camera(),
            vp,
            t.text_ui,
            t.text_micro,
        )?;
        Some((geom, t.text_ui, t.text_micro))
    });

    dynamic(move || {
        let Some((geom, text_ui, text_micro)) = layout.get() else {
            return view().pointer_events(PointerEvents::None);
        };
        let mut container = view()
            .test_id("direct:leader_tag")
            .absolute()
            .left(px(geom.tag_pos.x))
            .top(px(geom.tag_pos.y))
            .h(px(geom.tag_size[1]))
            .flex()
            .flex_row()
            .items_center()
            .rounded(ely_nsh_base::tokens::radius::NONE)
            .pointer_events(PointerEvents::None)
            .child(
                view()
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
                        text(geom.label)
                            .font_family("monospace")
                            .tabular_nums()
                            .text_size(px(text_ui))
                            .text_color(crate::theme::nsh::accent_foreground),
                    ),
            );
        if let (Some(sub), Some(sub_size)) = (geom.sub_label, geom.sub_tag_size) {
            let locked = geom.locked;
            container = container.child(
                view()
                    .test_id("direct:provenance_tag")
                    .w(px(sub_size[0]))
                    .h(px(sub_size[1]))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(TAG_PAD_X_PX))
                    .rounded(ely_nsh_base::tokens::radius::NONE)
                    .border_t(ely_nsh_base::tokens::stroke::HAIRLINE)
                    .border_r(ely_nsh_base::tokens::stroke::HAIRLINE)
                    .border_b(ely_nsh_base::tokens::stroke::HAIRLINE)
                    .border_color(crate::theme::nsh::border)
                    .bg(crate::theme::nsh::card)
                    .child(
                        text(sub)
                            .font_family("monospace")
                            .text_size(px(text_micro))
                            .text_color(move || {
                                if locked {
                                    crate::theme::nsh::accent_ink()
                                } else {
                                    crate::theme::nsh::dim()
                                }
                            }),
                    ),
            );
        }
        container
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HitRegion {
    Gizmo,
    Tag,
}

fn hit_region(wb: &Workbench, screen: Point2) -> Option<HitRegion> {
    let target = active_target(wb)?;
    if matches!(target.kind, DirectKind::Callout { .. }) {
        return None;
    }
    let view = wb.session().view();
    let cam = view.camera();
    let vp = view.viewport();
    let t = crate::theme::tokens(wb.dark);
    if let Some(leader) = leader_geometry(&target, cam, vp, t.text_ui, t.text_micro)
        && leader.contains_tag(screen)
    {
        return Some(HitRegion::Tag);
    }
    let origin = target.kind.origin();
    let axis = target.kind.axis();
    let wpp = m::world_per_px_at(cam, vp, origin)?;
    let (a_world, b_world) = match target.kind {
        DirectKind::FacePushPull { .. } => (origin, origin + axis * (FACE_ARROW_PX * wpp)),
        DirectKind::EdgeBlend { .. } => {
            let len = EDGE_ARROW_PX * wpp;
            (origin - axis * len, origin + axis * len)
        }
        DirectKind::Callout { .. } => return None,
    };
    let p0 = cam.project(a_world, vp)?.screen;
    let p1 = cam.project(b_world, vp)?.screen;
    let (d, _) = m::dist_point_to_seg_2d(screen, p0, p1);
    (d <= HIT_PX).then_some(HitRegion::Gizmo)
}

/// Project pointer motion onto the face normal or edge radial axis.
pub(in crate::shell_nsh) fn project_drag_delta(
    drag: &mut DirectDrag,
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
    let origin = drag.target.kind.origin();
    let axis = drag.target.kind.axis();
    let raw = if !drag.dragged_from_tag
        && let (Some(start_t), Some(cur_t)) = (
            drag.start_axis_t,
            m::axis_param_under_screen(cam, vp, origin, axis, screen),
        ) {
        f64::from(cur_t - start_t)
    } else {
        let wpp = m::world_per_px_at(cam, vp, origin)?;
        let (dx, dy) = (
            screen.x - drag.start_screen.x,
            screen.y - drag.start_screen.y,
        );
        let screen_delta = if let (Some(p0), Some(p1)) = (
            cam.project(origin, vp),
            cam.project(origin + axis * (FACE_ARROW_PX * wpp), vp),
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
        f64::from(screen_delta * wpp)
    };
    if !raw.is_finite() {
        return None;
    }
    let step = if coarse { COARSE_STEP } else { FINE_STEP };
    let snapped = (raw / step).round() * step;
    let clamped = match &drag.target.kind {
        DirectKind::FacePushPull { .. } => snapped.clamp(-500.0, 500.0),
        DirectKind::EdgeBlend { .. } => snapped.clamp(-MAX_BLEND_DIM, MAX_BLEND_DIM),
        DirectKind::Callout { .. } => return None,
    };
    Some(clean_zero_f64(clamped))
}

impl Workbench {
    pub(in crate::shell_nsh) fn direct_drag_active(&self) -> bool {
        self.gizmo().direct.drag.is_some()
    }

    pub(in crate::shell_nsh) fn update_direct_hover(&mut self, point: [f32; 2]) -> bool {
        let next = hit_region(self, Point2::new(point[0], point[1])).is_some();
        let prev = self.gizmo().direct.hover;
        if prev != next {
            self.gizmo_mut().direct.hover = next;
            true
        } else {
            false
        }
    }

    pub(in crate::shell_nsh) fn clear_direct_hover(&mut self) -> bool {
        if self.gizmo().direct.hover {
            self.gizmo_mut().direct.hover = false;
            true
        } else {
            false
        }
    }

    pub(in crate::shell_nsh) fn begin_direct_drag_at(&mut self, point: [f32; 2]) -> bool {
        let screen = Point2::new(point[0], point[1]);
        let Some(region) = hit_region(self, screen) else {
            return false;
        };
        let Some(target) = active_target(self) else {
            return false;
        };
        let view = self.session().view();
        let cam = *view.camera();
        let vp = view.viewport();
        let start_axis_t =
            m::axis_param_under_screen(&cam, vp, target.kind.origin(), target.kind.axis(), screen);
        let revision = self.session().revision();
        self.gizmo_mut().direct.drag = Some(DirectDrag {
            target,
            start_screen: screen,
            start_axis_t,
            current_delta: 0.0,
            moved: false,
            dragged_from_tag: region == HitRegion::Tag,
            revision,
            error: None,
        });
        true
    }

    pub(in crate::shell_nsh) fn move_direct_drag(
        &mut self,
        point: [f32; 2],
        coarse: bool,
    ) -> Result<(), CommandError> {
        let screen = Point2::new(point[0], point[1]);
        let view = self.session().view();
        let cam = *view.camera();
        let vp = view.viewport();
        let live_rev = self.session().revision();

        let (target, next_delta) = {
            let Some(drag) = self.gizmo_mut().direct.drag.as_mut() else {
                return Ok(());
            };
            if drag.revision != live_rev {
                self.cancel_gizmo();
                return Err(CommandError::Refused(
                    "model changed during direct manipulation".into(),
                ));
            }
            let Some(next) = project_drag_delta(drag, &cam, vp, screen, coarse) else {
                return Ok(());
            };
            if (next - drag.current_delta).abs() < 1e-6 && drag.error.is_none() {
                return Ok(());
            }
            (drag.target.clone(), next)
        };

        if next_delta.abs() < 1e-6 {
            if let Some(drag) = self.gizmo_mut().direct.drag.as_mut() {
                drag.current_delta = 0.0;
                drag.error = None;
            }
            self.set_direct_preview(None);
            return Ok(());
        }

        let ui = self.command_snapshot();
        let plan = match resolve_command(self.session(), &target, next_delta) {
            Ok(plan) => plan,
            Err(msg) => {
                let err = CommandError::Refused(msg);
                if let Some(drag) = self.gizmo_mut().direct.drag.as_mut() {
                    drag.error = Some(err.clone());
                }
                self.set_direct_preview(None);
                return Err(err);
            }
        };

        let mut scratch = self.session().clone_document();
        match self
            .registry
            .call(plan.command, plan.params, &mut scratch, &ui)
        {
            Ok(_) => {
                let preview = self.session().preview_scene(&scratch);
                if let Some(drag) = self.gizmo_mut().direct.drag.as_mut() {
                    drag.current_delta = next_delta;
                    drag.error = None;
                }
                self.set_direct_preview(Some(preview));
                Ok(())
            }
            Err(err) => {
                if let Some(drag) = self.gizmo_mut().direct.drag.as_mut() {
                    drag.error = Some(err.clone());
                }
                self.set_direct_preview(None);
                Err(err)
            }
        }
    }

    pub(in crate::shell_nsh) fn end_direct_drag(&mut self) -> Result<(), CommandError> {
        let Some(drag) = self.gizmo_mut().direct.drag.take() else {
            return Ok(());
        };
        self.set_direct_preview(None);
        if drag.revision != self.session().revision() {
            return Err(CommandError::Refused(
                "model changed during direct manipulation".into(),
            ));
        }
        if let Some(err) = drag.error {
            self.status = err.to_string();
            return Err(err);
        }
        if !drag.moved || drag.current_delta.abs() < 1e-6 {
            return Ok(());
        }
        let plan = match resolve_command(self.session(), &drag.target, drag.current_delta) {
            Ok(plan) => plan,
            Err(msg) => {
                self.status = msg.clone();
                return Err(CommandError::Refused(msg));
            }
        };
        self.call(plan.command, plan.params)?;
        if let Some(note) = plan.status_note {
            self.status = note;
        }
        Ok(())
    }

    pub(in crate::shell_nsh) fn viewport_gizmo_active(&self) -> bool {
        self.joint_drag_active() || self.direct_drag_active()
    }

    pub(in crate::shell_nsh) fn begin_viewport_gizmo_at(&mut self, point: [f32; 2]) -> bool {
        self.begin_joint_drag_at(point) || self.begin_direct_drag_at(point)
    }

    pub(in crate::shell_nsh) fn move_viewport_gizmo(
        &mut self,
        point: [f32; 2],
        coarse: bool,
    ) -> Result<(), CommandError> {
        if self.joint_drag_active() {
            self.move_joint_drag(point, coarse)
        } else if self.direct_drag_active() {
            self.move_direct_drag(point, coarse)
        } else {
            Ok(())
        }
    }

    pub(in crate::shell_nsh) fn end_viewport_gizmo(&mut self) -> Result<(), CommandError> {
        if self.joint_drag_active() {
            self.end_joint_drag()
        } else if self.direct_drag_active() {
            self.end_direct_drag()
        } else {
            Ok(())
        }
    }

    pub(in crate::shell_nsh) fn update_viewport_gizmo_hover(&mut self, point: [f32; 2]) -> bool {
        self.update_joint_hover(point) | self.update_direct_hover(point)
    }

    pub(in crate::shell_nsh) fn leave_viewport_gizmo(&mut self) -> bool {
        let changed =
            self.clear_joint_hover() | self.clear_direct_hover() | self.viewport_gizmo_active();
        if self.viewport_gizmo_active()
            && let Err(err) = self.end_viewport_gizmo()
        {
            eprintln!("viewport gizmo leave: {err}");
        }
        changed
    }
}

#[cfg(test)]
#[path = "direct_gizmo_tests.rs"]
mod tests;
