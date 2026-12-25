//! Per-tab manipulation previews. A drag applies its captured row once on release.
use super::*;
use crate::manipulator::{self as m, GizmoDrag, GizmoHandle, GizmoMode, ProjectedGizmo};
use cadio_viewer::{Point2, SceneEntity};
#[derive(Default)]
pub(in crate::shell_nsh) struct GizmoState {
    pub(in crate::shell_nsh) mode: GizmoMode,
    pub(in crate::shell_nsh) inline: Option<(String, String)>,
    pub(in crate::shell_nsh) hover: Option<String>,
    pub(in crate::shell_nsh) drag: Option<GizmoDrag>,
    pub(in crate::shell_nsh) joint: crate::shell_nsh::viewport::joint_gizmo::JointGizmoState,
    pub(in crate::shell_nsh) direct: crate::shell_nsh::viewport::direct_gizmo::DirectGizmoState,
    preview: Option<Vec<SceneEntity>>,
    generation: u64,
    revision: u64,
    error: Option<CommandError>,
}
impl Workbench {
    pub(in crate::shell_nsh) fn face_count(&self) -> usize {
        self.session()
            .view()
            .selection()
            .picks()
            .iter()
            .filter(|p| p.kind == cadio_viewer::PickKind::Face)
            .count()
    }

    pub(in crate::shell_nsh) fn gizmo(&self) -> &GizmoState {
        &self.tabs[self.active].gizmo
    }
    pub(in crate::shell_nsh) fn gizmo_mut(&mut self) -> &mut GizmoState {
        &mut self.tabs[self.active].gizmo
    }
    pub(in crate::shell_nsh) fn gizmo_preview_scene(&self) -> Option<&[SceneEntity]> {
        self.gizmo().preview.as_deref()
    }
    pub(in crate::shell_nsh) fn gizmo_generation(&self) -> u64 {
        self.gizmo().generation
    }
    pub(in crate::shell_nsh) fn set_direct_preview(&mut self, preview: Option<Vec<SceneEntity>>) {
        let g = self.gizmo_mut();
        g.preview = preview;
        g.generation = g.generation.wrapping_add(1);
    }
    fn handles_for(&self, scene: &[SceneEntity]) -> Vec<GizmoHandle> {
        if self.sketch_open()
            || self.picker
            || self.drawing().is_open()
            || self.previewed_task().is_some()
        {
            return vec![];
        }
        let s = self.session();
        let id = s.selected_feature_ids();
        let feature = (id.len() == 1)
            .then(|| s.features().iter().find(|f| f.id == id[0]))
            .flatten();
        let mut handles = m::handles(
            s,
            &self.registry,
            scene,
            self.gizmo().mode,
            self.task.as_ref().map(|t| (t.command.as_str(), &t.params)),
            feature,
        );
        if self.task.is_some() {
            for h in &mut handles {
                if h.row.command == "doc.set_pending_param" {
                    h.row.command = "ui.task_param";
                }
            }
        }
        handles
    }
    pub(in crate::shell_nsh) fn current_handles(&self) -> Vec<GizmoHandle> {
        if self.session().view().selection().picks().is_empty()
            && self.task.is_none()
            && self.session().pending().is_none()
        {
            return vec![];
        }
        if let Some(s) = self
            .gizmo_preview_scene()
            .or_else(|| self.task_preview_scene())
        {
            self.handles_for(s)
        } else {
            self.handles_for(&self.session().scene())
        }
    }
    pub(in crate::shell_nsh) fn gizmo_primitives(
        &self,
        scene: &[SceneEntity],
    ) -> Vec<crate::gpu::GizmoPrimitive> {
        let view = self.session().view();
        let mut handles = self.handles_for(scene);
        handles.retain(|h| !h.is_bore());
        m::primitives(
            &handles,
            view.camera(),
            view.viewport(),
            &crate::theme::tokens(self.dark),
            self.gizmo().drag.as_ref(),
            self.gizmo().hover.as_deref(),
        )
    }
    pub(in crate::shell_nsh) fn begin_ring_at(&mut self, point: [f32; 2]) -> bool {
        if self.gizmo().mode != GizmoMode::Rotate {
            return false;
        }
        let p = Point2::new(point[0], point[1]);
        let v = self.session().view();
        if let Some(hit) = m::ring_under(self.current_handles(), v.camera(), v.viewport(), p) {
            self.begin_gizmo(&hit.name, p).is_ok()
        } else {
            false
        }
    }
    pub(in crate::shell_nsh) fn projected_gizmos(&self) -> Vec<ProjectedGizmo> {
        let v = self.session().view();
        self.current_handles()
            .into_iter()
            .filter_map(|h| m::project_handle(h, v.camera(), v.viewport()))
            .collect()
    }
    pub(super) fn gizmo_command(
        &mut self,
        id: &str,
        params: &Value,
        policy: Option<&Policy>,
    ) -> Option<Result<CallOutcome, CommandError>> {
        if !matches!(id, "ui.gizmo_mode" | "ui.gizmo_set" | "ui.gizmo_drag") {
            return None;
        }
        Some(self.run_gizmo(id, params, policy))
    }
    fn run_gizmo(
        &mut self,
        id: &str,
        params: &Value,
        policy: Option<&Policy>,
    ) -> Result<CallOutcome, CommandError> {
        let ui = self.command_snapshot();
        let tab = &mut self.tabs[self.active];
        let mut out = self
            .registry
            .call(id, params.clone(), &mut tab.session, &ui)?;
        if id == "ui.gizmo_mode" {
            let mode = params["mode"]
                .as_str()
                .and_then(GizmoMode::parse)
                .unwrap_or(match tab.gizmo.mode {
                    GizmoMode::Dimension => GizmoMode::Move,
                    GizmoMode::Move => GizmoMode::Rotate,
                    GizmoMode::Rotate => GizmoMode::Off,
                    GizmoMode::Off => GizmoMode::Dimension,
                });
            self.cancel_gizmo();
            self.tabs[self.active].gizmo.mode = mode;
            out.result = json!({"mode":mode.as_str()});
            return Ok(out);
        }
        let name = params["handle"].as_str().unwrap_or_default();
        let h = self.find_gizmo(name)?;
        let next = if id == "ui.gizmo_drag" {
            let delta = params["delta"]
                .as_f64()
                .ok_or_else(|| refusal("ui.gizmo_drag requires numeric delta"))?
                as f32;
            let mut v = h.row.value + delta * h.scale;
            if params["snap"] == true {
                let step = if h.is_rotate { 15. } else { 1. };
                v = (v / step).round() * step;
            }
            v
        } else {
            params["value"]
                .as_f64()
                .ok_or_else(|| refusal("ui.gizmo_set requires numeric value"))? as f32
        }
        .clamp(h.row.min, h.row.max);
        self.cancel_gizmo();
        self.commit_gizmo(&h, next, policy)?;
        out.result = json!({"applied":true,"handle":name,"value":next});
        Ok(out)
    }
    fn find_gizmo(&self, name: &str) -> Result<GizmoHandle, CommandError> {
        self.current_handles()
            .into_iter()
            .find(|h| h.name == name)
            .ok_or_else(|| refusal(format!("no active gizmo handle is named `{name}`")))
    }
    fn commit_gizmo(
        &mut self,
        h: &GizmoHandle,
        next: f32,
        policy: Option<&Policy>,
    ) -> Result<(), CommandError> {
        if (next - h.row.value).abs() > 1e-6
            || (!h.is_session_edit && h.name != "gizmo:face_offset")
        {
            let (id, params) =
                crate::dimension_edit::resolve_handle(self.session(), h, next).map_err(refusal)?;
            self.dispatch(id, params, policy)?;
        }
        Ok(())
    }
    pub(in crate::shell_nsh) fn inline_gizmo_value(&self, name: &str, v: f64) -> f64 {
        self.find_gizmo(name)
            .map_or(v, |h| v / f64::from(h.input_scale()))
    }
    pub(in crate::shell_nsh) fn begin_gizmo(
        &mut self,
        name: &str,
        p: Point2,
    ) -> Result<(), CommandError> {
        let h = self.find_gizmo(name)?;
        let v = self.session().view();
        let g = m::begin_drag(h, v.camera(), v.viewport(), p);
        self.cancel_gizmo();
        let revision = self.session().revision();
        let tab = &mut self.tabs[self.active];
        tab.gizmo.revision = revision;
        tab.gizmo.drag = Some(g);
        Ok(())
    }
    pub(in crate::shell_nsh) fn move_gizmo(
        &mut self,
        p: Point2,
        coarse: bool,
    ) -> Result<(), CommandError> {
        let ui = self.command_snapshot();
        let tab = &mut self.tabs[self.active];
        let Some(d) = tab.gizmo.drag.as_mut() else {
            return Ok(());
        };
        if tab.gizmo.revision != tab.session.revision() {
            self.cancel_gizmo();
            return Err(refusal("model changed during manipulation"));
        }
        let v = tab.session.view();
        let Some(next) = m::drag_value(d, v.camera(), v.viewport(), p, coarse) else {
            return Ok(());
        };
        if (next - d.current_value).abs() < 1e-5 && tab.gizmo.error.is_none() {
            return Ok(());
        }
        let h = &d.handle;
        let mut scratch = tab.session.clone_document();
        let result = (|| -> Result<(), CommandError> {
            if h.row.command == "doc.set_pending_param"
                || (h.row.command == "ui.task_param" && tab.session.pending().is_some())
            {
                let pending = tab
                    .session
                    .pending()
                    .ok_or_else(|| refusal("preview closed during drag"))?;
                let mut values = pending.values();
                crate::session::params::set_task_param(
                    &self.registry,
                    pending.label(),
                    &mut values,
                    &h.row.key,
                    json!(next),
                );
                scratch
                    .begin_command(pending.label(), values)
                    .map_err(refusal)?;
                if let Some(e) = scratch.pending().and_then(|p| p.error.as_ref()) {
                    return Err(refusal(e.clone()));
                }
            } else if h.row.command == "ui.task_param" {
                let task = self
                    .task
                    .as_ref()
                    .ok_or_else(|| refusal("task closed during drag"))?;
                let mut values = task.params.clone();
                crate::session::params::set_task_param(
                    &self.registry,
                    &task.command,
                    &mut values,
                    &h.row.key,
                    json!(next),
                );
                self.registry
                    .call(&task.command, values, &mut scratch, &ui)?;
            } else {
                let (id, params) = crate::dimension_edit::resolve_handle(&tab.session, h, next)
                    .map_err(refusal)?;
                self.registry.call(id, params, &mut scratch, &ui)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            tab.gizmo.error = Some(e.clone());
            tab.gizmo.preview = None;
            tab.gizmo.generation = tab.gizmo.generation.wrapping_add(1);
            return Err(e);
        }
        tab.gizmo.error = None;
        d.current_value = next;
        tab.gizmo.preview = Some(tab.session.preview_scene(&scratch));
        tab.gizmo.generation = tab.gizmo.generation.wrapping_add(1);
        Ok(())
    }
    pub(in crate::shell_nsh) fn end_gizmo(&mut self) -> Result<(), CommandError> {
        let tab = &mut self.tabs[self.active];
        let Some(d) = tab.gizmo.drag.take() else {
            return Ok(());
        };
        tab.gizmo.preview = None;
        tab.gizmo.generation = tab.gizmo.generation.wrapping_add(1);
        if tab.gizmo.revision != tab.session.revision() {
            return Err(refusal("model changed during manipulation"));
        }
        if let Some(e) = tab.gizmo.error.take() {
            return Err(e);
        }
        if d.moved {
            if (d.current_value - d.handle.row.value).abs() > 1e-6 {
                let (id, params) =
                    crate::dimension_edit::resolve_handle(&tab.session, &d.handle, d.current_value)
                        .map_err(refusal)?;
                self.call(id, params)?;
            }
        } else {
            let factor = d.handle.input_scale();
            tab.gizmo.inline = Some((d.handle.name, (factor * d.handle.row.value).to_string()));
        }
        Ok(())
    }
    pub(in crate::shell_nsh) fn cancel_gizmo(&mut self) -> bool {
        let tab = &mut self.tabs[self.active];
        let joint_drag = tab.gizmo.joint.drag.take();
        if let Some(drag) = &joint_drag
            && drag.edit_started
        {
            tab.session.end_edit();
        }
        tab.gizmo.joint.hover = false;
        let joint_inline = tab.gizmo.joint.inline.take();
        let direct_drag = tab.gizmo.direct.drag.take();
        let direct_inline = tab.gizmo.direct.inline.take();
        tab.gizmo.direct.hover = false;
        let g = &mut tab.gizmo;
        let active = joint_drag.is_some()
            | joint_inline.is_some()
            | direct_drag.is_some()
            | direct_inline.is_some()
            | g.drag.take().is_some()
            | g.inline.take().is_some()
            | g.preview.take().is_some();
        g.hover = None;
        g.error = None;
        if active {
            g.generation = g.generation.wrapping_add(1);
        }
        active
    }
    pub(in crate::shell_nsh) fn type_gizmo(&mut self, value: &str) {
        if let Some((_, buf)) = &mut self.tabs[self.active].gizmo.inline {
            *buf = value.into();
        }
    }
    pub(in crate::shell_nsh) fn hover_gizmo(&mut self, name: Option<String>) {
        self.tabs[self.active].gizmo.hover = name;
    }

    pub(in crate::shell_nsh) fn sync_gizmo_selection(&mut self) {
        let picks = self.session().view().selection().picks();
        if !picks.is_empty()
            && picks.iter().all(|p| {
                matches!(
                    p.kind,
                    cadio_viewer::PickKind::Face | cadio_viewer::PickKind::Edge
                )
            })
            && self.gizmo().mode == crate::manipulator::GizmoMode::Move
        {
            self.gizmo_mut().mode = crate::manipulator::GizmoMode::Dimension;
        }
        let g = self.gizmo_mut();
        g.direct.inline = None;
        g.joint.inline = None;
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
        let direct_or_joint = self.update_joint_hover(point) | self.update_direct_hover(point);
        if self.gizmo().joint.hover || self.gizmo().direct.hover {
            if self.gizmo().hover.is_some() {
                self.gizmo_mut().hover = None;
                return true;
            }
            return direct_or_joint;
        }
        let next = if self.gizmo().drag.is_none() && self.gizmo().inline.is_none() {
            let p = Point2::new(point[0], point[1]);
            let v = self.session().view();
            let handles = self.current_handles();
            m::ring_under(handles.clone(), v.camera(), v.viewport(), p)
                .or_else(|| m::arrow_under(handles, v.camera(), v.viewport(), p))
                .map(|h| h.name)
        } else {
            None
        };
        if self.gizmo().hover != next {
            self.gizmo_mut().hover = next;
            true
        } else {
            direct_or_joint
        }
    }

    pub(in crate::shell_nsh) fn leave_viewport_gizmo(&mut self) -> bool {
        let changed =
            self.clear_joint_hover() | self.clear_direct_hover() | self.viewport_gizmo_active();
        if self.viewport_gizmo_active()
            && let Err(err) = self.end_viewport_gizmo()
        {
            tracing::warn!(target: "cadio::gizmo", %err, "viewport gizmo leave failed");
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offsetting_another_face_appends_an_operation_and_keeps_the_authored_offset() {
        let mut w = Workbench::new();
        let source = r#"use cadio_design::Part;
pub fn plate() -> Part {
    Part::new("plate").box_("b", 20.0, 20.0, 5.0, 5.0).offset_faces("off", "b", [0], 2.0)
}"#;
        w.call("doc.apply_rust_dsl", json!({"source":source}))
            .unwrap();
        let body = w.session().features()[0].id.clone();
        let prior = w.session().program().to_vec();
        let handle = (1..6)
            .find_map(|index| {
                w.call("select.face", json!({"entity":body,"index":index}))
                    .unwrap();
                w.find_gizmo("gizmo:face_offset").ok()
            })
            .expect("a second face with a direct offset handle");
        assert!(
            w.session()
                .ast_ownership_for_feature_param(&body, "distance")
                .is_some()
        );
        // Adding the body preserves the one explicit offset target.
        w.call("select.entity", json!({"entity":body,"additive":true}))
            .unwrap();
        assert_eq!(w.session().selected_body_faces(&body).len(), 1);
        let mixed = w.find_gizmo("gizmo:face_offset").unwrap();
        assert_eq!(mixed.row.base, handle.row.base);
        assert_eq!(mixed.origin, handle.origin);
        // The face must also own the handle origin when the body was picked first.
        let index = w.session().selected_body_faces(&body)[0];
        w.call("select.entity", json!({"entity":body})).unwrap();
        assert!(w.find_gizmo("gizmo:face_offset").is_err());
        w.call(
            "select.face",
            json!({"entity":body,"index":index,"additive":true}),
        )
        .unwrap();
        let reversed = w.find_gizmo("gizmo:face_offset").unwrap();
        assert_eq!(reversed.row.base, handle.row.base);
        assert_eq!(reversed.origin, handle.origin);
        w.call("ui.gizmo_set", json!({"handle":handle.name,"value":1.0}))
            .unwrap();
        let program = w.session().program();
        assert_eq!(program.len(), prior.len() + 1);
        assert_eq!(
            program[prior.len() - 1].params,
            prior.last().unwrap().params
        );
        let offset = &program.last().unwrap().params;
        assert_eq!(offset["distance"], 1.0);
        assert_eq!(offset["faces"], handle.row.base["faces"]);
        w.call("doc.undo", json!({})).unwrap();
        assert_eq!(w.session().program().len(), prior.len());
        assert_eq!(w.session().authored_rust_source(), Some(source));
    }

    #[test]
    fn the_visible_rotation_tube_picks_from_its_arc_previews_a_sweep_and_commits_once() {
        let mut w = Workbench::new();
        let entity = w
            .call(
                "doc.create_body",
                json!({"width":8.,"height":5.,"above":4.,"below":1.}),
            )
            .unwrap()
            .result["id"]
            .clone();
        w.call("doc.create_body", json!({})).unwrap();
        w.call("ui.isolate", json!({"id":entity})).unwrap();
        w.call("select.entity", json!({"entity":entity})).unwrap();
        w.session_mut().view_mut().set_viewport(800., 600.);
        w.call("ui.gizmo_mode", json!({"mode":"rotate"})).unwrap();
        let handles = w.current_handles();
        let spin = handles
            .iter()
            .find(|h| h.name == "gizmo:rotate:spin")
            .unwrap();
        let camera = *w.session().view().camera();
        let vp = w.session().view().viewport();
        let (u, v) = m::ring_basis(spin.axis);
        let radius = m::world_per_px_at(&camera, vp, spin.origin).unwrap() * m::RING_RADIUS_PX;
        let point = |a: f32| {
            camera
                .project(spin.origin + (u * a.cos() + v * a.sin()) * radius, vp)
                .unwrap()
                .screen
        };
        let angle = (1..63)
            .map(|i| i as f32 * std::f32::consts::TAU / 64.)
            .find(|a| {
                let p = point(*a);
                let badge = m::project_handle(spin.clone(), &camera, vp).unwrap().tip;
                (p.x - badge.x).hypot(p.y - badge.y) > 24.
                    && m::ring_under(handles.clone(), &camera, vp, p)
                        .is_some_and(|h| h.name == spin.name)
            })
            .unwrap();
        let start = point(angle);
        let end = point(angle + 16_f32.to_radians());
        let undo = w.session().undo_depth();
        assert!(w.begin_ring_at([start.x, start.y]));
        w.move_gizmo(end, true).unwrap();
        assert_eq!(w.session().features()[0].placement.spin, 0.);
        assert!(!w.gizmo_preview_scene().unwrap()[1].visible);
        let mesh = w.gizmo_primitives(w.gizmo_preview_scene().unwrap());
        assert!(mesh.iter().any(|p|p.active && matches!(p.kind,crate::gpu::GizmoMeshKind::Ring{sweep:Some((_,arc)),..} if (arc.to_degrees()-15.).abs()<0.01)));
        w.end_gizmo().unwrap();
        assert_eq!(w.session().features()[0].placement.spin, 15.);
        assert_eq!(w.session().undo_depth(), undo + 1);
        assert!(w.gizmo_preview_scene().is_none());
    }
}
