//! A local restore applies only the recorded parameter delta to the live document.
//! No files, source buffers, snapshots, or unrelated edits are rewound.
use super::*;

type Parameters = BTreeMap<String, String>;
type Changes = BTreeMap<String, (String, String)>;
pub(super) struct Restore {
    changes: Changes,
    bindings: Parameters,
    #[allow(dead_code)]
    volume_delta: Option<f64>,
}

impl Restore {
    pub(super) fn capture(request: &Request, doc: &Session) -> Option<(Parameters, Option<f64>)> {
        let parameter_task = match request.id.as_str() {
            "doc.set_parameter" => true,
            "plan.run" => request.params["steps"].as_array().is_some_and(|steps| {
                !steps.is_empty() && steps.iter().all(|s| s["id"] == "doc.set_parameter")
            }),
            _ => false,
        };
        (parameter_task && doc.active_configuration().is_none())
            .then(|| (doc.parameters().clone(), Self::part_volume(doc)))
    }

    fn part_volume(doc: &Session) -> Option<f64> {
        let [part] = doc.computed_features() else {
            return None;
        };
        if part.suppressed || part.occurrence().is_some() {
            return None;
        }
        part.volume()
    }

    fn from_edit((before, volume): (Parameters, Option<f64>), doc: &Session) -> Option<Self> {
        if !before.keys().eq(doc.parameters().keys()) {
            return None;
        }
        let changes: BTreeMap<_, _> = before
            .into_iter()
            .filter_map(|(name, old)| {
                let new = &doc.parameters()[&name];
                (old != *new).then(|| (name, (old, new.clone())))
            })
            .collect();
        (!changes.is_empty()).then(|| Self {
            changes,
            bindings: doc.bindings().clone(),
            volume_delta: volume.and_then(|v| Self::part_volume(doc).map(|new| new - v)),
        })
    }

    fn parameters_before(&self, doc: &Session) -> Parameters {
        let mut parameters = doc.parameters().clone();
        for (name, (old, _)) in &self.changes {
            parameters.insert(name.clone(), old.clone());
        }
        parameters
    }

    fn check(&self, doc: &Session) -> Result<(), String> {
        if doc.active_configuration().is_some() || doc.bindings() != &self.bindings {
            return Err("Bindings or configuration changed".into());
        }
        for (name, (_, applied)) in &self.changes {
            if doc.parameters().get(name) != Some(applied) {
                return Err(format!("{name} changed since this task"));
            }
        }
        Ok(())
    }
}

impl Workbench {
    pub(super) fn finish_task(
        &mut self,
        request: &Request,
        response: &Response,
        before: Option<(Parameters, Option<f64>)>,
    ) {
        let Some(entry) = self.agent.journal.first() else {
            return;
        };
        let (sequence, ok, mutated) = (entry.sequence, entry.ok, entry.mutated);
        if let Some(last) = self.agent.journal.last() {
            self.restores.retain(|seq, _| *seq >= last.sequence);
            self.failed_plans.retain(|seq, _| *seq >= last.sequence);
            if self
                .previewed_task()
                .is_some_and(|seq| !self.restores.contains_key(&seq))
            {
                self.end_task_preview();
            }
        }
        if request.id == "plan.run"
            && let Some(report) = &response.result
            && report["ok"] == false
        {
            let action = if report["rolled_back"] == true {
                "rolled back"
            } else {
                "check document"
            };
            let reason = report["steps"]
                .as_array()
                .and_then(|steps| steps.last())
                .and_then(|step| step["error"]["message"].as_str())
                .unwrap_or("Plan stopped");
            self.failed_plans
                .insert(sequence, format!("{action} · {reason}"));
        }
        if !ok || self.failed_plans.contains_key(&sequence) {
            self.end_task_preview();
            self.agent_open = true;
            self.agent_filter = builtin::AgentFilterName::Refused;
        } else if mutated
            && self.owns_entry(sequence)
            && let Some(restore) = before.and_then(|p| Restore::from_edit(p, self.session()))
        {
            self.restores.insert(sequence, restore);
        }
    }

    fn checked_restore(&self, sequence: u64) -> Result<&Restore, String> {
        if !self.owns_entry(sequence) {
            return Err("Different document".into());
        }
        let doc = self.session();
        let restore = self
            .restores
            .get(&sequence)
            .ok_or("Task is no longer available")?;
        if self.task.is_some()
            || self.typed.active().is_some()
            || self.sketch_open()
            || doc.pending().is_some()
            || self.panels().source_draft.is_some()
            || self.source().rust_dirty
            || self.review().pending.is_some()
            || doc.rollback() != doc.features().len()
        {
            return Err("Finish the active edit or review first".into());
        }
        restore.check(doc)?;
        Ok(restore)
    }

    #[cfg(test)]
    pub(in crate::shell_nsh) fn task_result(
        &self,
        sequence: u64,
    ) -> Option<(&Changes, Option<f64>)> {
        let task = self.restores.get(&sequence)?;
        Some((&task.changes, task.volume_delta))
    }

    pub(in crate::shell_nsh) fn previewed_task(&self) -> Option<u64> {
        self.review().rollback_preview.as_ref().map(|p| p.sequence)
    }

    pub(in crate::shell_nsh) fn end_task_preview(&mut self) {
        let panel = &mut self.tabs[self.active].review;
        if panel.rollback_preview.take().is_some() {
            panel.generation = panel.generation.wrapping_add(1);
        }
    }

    // Rebuild a detached copy with only this task's driving expressions reverted.
    // Later unrelated edits stay in both views. The live document owns the camera.
    pub(in crate::shell_nsh) fn compare_task(
        &mut self,
        sequence: u64,
        revision: u64,
        before: bool,
    ) -> Result<(), CommandError> {
        if self.session().revision() != revision {
            return Err(refusal("Document changed. Review the task again."));
        }
        if !before {
            self.end_task_preview();
            return Ok(());
        }
        let task = self.checked_restore(sequence).map_err(refusal)?;
        let mut preview = self.session().clone_document();
        preview
            .apply_parameter_changes(
                &self.registry,
                task.parameters_before(self.session()),
                task.bindings.clone(),
            )
            .map_err(refusal)?;
        let scene = self.session().preview_scene(&preview);
        // Resolve the annotation against rebuilt geometry. It has no hit target.
        let bore = if self.motor_available()
            && task.changes.contains_key("bore")
            && let [feature] = preview.computed_features()
            && let Some(face) = studio::bore_face(feature)
            && let Some(handle) = crate::manipulator::handles(
                &preview,
                &self.registry,
                &scene,
                crate::manipulator::GizmoMode::Dimension,
                None,
                Some(feature),
            )
            .into_iter()
            .find(|h| h.is_bore())
        {
            Some(crate::shell_nsh::review::PreviewBore {
                face,
                origin: handle.origin,
                diameter: handle.row.value * 2.,
            })
        } else {
            None
        };
        let panel = &mut self.tabs[self.active].review;
        panel.rollback_preview = Some(crate::shell_nsh::review::RollbackPreview {
            sequence,
            scene,
            bore,
        });
        panel.generation = panel.generation.wrapping_add(1);
        Ok(())
    }

    pub(in crate::shell_nsh) fn comparison_bore(&self) -> Option<(u64, f32)> {
        if !(self.agent_open || self.review().rollback_preview.is_some())
            || !self.motor_available()
            || self.agent_filter == builtin::AgentFilterName::Refused
        {
            return None;
        }
        if let Some(preview) = &self.review().rollback_preview {
            preview.bore?;
            return Some((
                preview.sequence,
                *self.session().evaluated_parameters().get("bore")? as f32,
            ));
        }
        let (&seq, task) = self
            .restores
            .iter()
            .rev()
            .find(|(seq, _)| self.owns_entry(**seq))?;
        self.checked_restore(seq).ok()?;
        let (old, _) = task.changes.get("bore")?;
        let diameter = old.parse::<f32>().ok()?;
        (diameter.is_finite() && diameter > 0.).then_some((seq, diameter))
    }

    pub(in crate::shell_nsh) fn restore_label(
        &self,
        sequence: u64,
    ) -> Option<Result<String, String>> {
        self.restores.get(&sequence)?;
        Some(self.checked_restore(sequence).map(|restore| {
            restore
                .changes
                .iter()
                .map(|(name, (old, applied))| format!("{name} {applied} → {old}"))
                .collect::<Vec<_>>()
                .join(", ")
        }))
    }

    pub(in crate::shell_nsh) fn restore_task(
        &mut self,
        sequence: u64,
        revision: u64,
    ) -> Result<(), CommandError> {
        let before = (self.active_tab_id(), self.session().revision());
        if revision != before.1 {
            return Err(refusal("Document changed. Review the task again."));
        }
        let restore = self.checked_restore(sequence).map_err(refusal)?;
        let parameters = restore.parameters_before(self.session());
        let bindings = self.session().bindings().clone();
        self.tabs[self.active]
            .session
            .apply_parameter_changes(&self.registry, parameters, bindings)
            .map_err(refusal)?;
        self.end_task_preview();
        self.restores.remove(&sequence);
        self.cancel_gizmo();
        self.cancel_source_scrub();
        self.clear_sweep();
        self.after_edit("doc.set_parameter", before);
        self.status = format!("Restored task #{sequence} · Undo available");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AgentCore;

    fn plate() -> Workbench {
        let mut w = Workbench::new();
        let text = include_str!("../../../../../examples/gallery/motor_plate.cadio");
        w.call("doc.load_text", json!({"text":text})).unwrap();
        w
    }

    fn plan(w: &mut Workbench, final_diameter: &str) {
        let request = Request {
            id: "plan.run".into(),
            params: json!({"steps":[
                {"id":"doc.set_parameter", "params":{"name":"bore","expr":"22"}},
                {"id":"doc.set_parameter", "params":{"name":"bore","expr":final_diameter}}
            ]}),
            if_revision: Some(w.session().revision()),
            allow_paths: vec![],
            token: String::new(),
        };
        let response = w.answer_agent(&mut AgentCore::new(), request);
        assert!(response.ok, "{response:?}");
    }

    #[test]
    fn observing_the_journal_keeps_visible_task_controls_pressable_before_remeasurement() {
        use nsh_core::prelude::*;
        use nsh_ui_sdk::{AgentCoreHarness, AgentStep};
        let (mut harness, (state, changed)) =
            AgentCoreHarness::mount_with_tokens(Some(crate::theme::nsh::default_tokens()), || {
                let mut w = plate();
                plan(&mut w, "22.4");
                let state = std::rc::Rc::new(std::cell::RefCell::new(w));
                let changed = signal(0);
                (
                    crate::shell_nsh::workbench(state.clone(), changed, view()),
                    (state, changed),
                )
            });
        harness.flush_tasks();
        // Opening a tab only needs to update the document switcher.
        assert!(
            state
                .borrow()
                .handles
                .contains_key("workspace:history_panel")
        );
        state.borrow_mut().call("ui.new_tab", json!({})).unwrap();
        harness.with_agent(move |_| changed.update(|v| *v += 1));
        assert!(
            state
                .borrow()
                .handles
                .contains_key("workspace:history_panel")
        );
        state
            .borrow_mut()
            .call("ui.close_tab", json!({"discard":true}))
            .unwrap();
        harness.with_agent(move |_| changed.update(|v| *v += 1));
        for name in ["workspace:history_panel", "focus:history:tab:agent"] {
            let result = harness.act(&[AgentStep::new(format!("cadio.{name}"), "press")]);
            assert!(result[0].ok, "{result:?}");
        }
        let mut core = AgentCore::from_state(state.borrow().agent.clone());
        let call = |core: &mut AgentCore, id: &str, params: Value| {
            let response = state.borrow_mut().answer_agent(
                core,
                Request {
                    id: id.into(),
                    params,
                    if_revision: None,
                    allow_paths: vec![],
                    token: String::new(),
                },
            );
            assert!(response.ok, "{id}: {response:?}");
            response.result.unwrap()
        };
        for name in ["agent:before:1", "agent:current:1", "agent:restore:1"] {
            harness.flush_tasks();
            let snapshot = call(&mut core, "observe.handles", json!({}));
            assert!(
                snapshot["handles"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|h| h["name"] == name && h["enabled"] == true),
                "{name}"
            );
            // The query itself appends to the journal. The next request may arrive
            // after that commit but before any newly mounted controls are measured.
            harness.with_agent(move |_| changed.update(|v| *v += 1));
            call(&mut core, "system.press", json!({"name":name}));
            harness.with_agent(move |_| changed.update(|v| *v += 1));
        }
        assert_eq!(state.borrow().session().parameters()["bore"], "21");
    }

    #[test]
    fn sdk_restores_the_whole_task_keeping_a_later_thickness_edit_and_one_undo() {
        use nsh_core::prelude::*;
        use nsh_ui_sdk::{AgentCoreHarness, AgentStep};
        let (mut harness, state) =
            AgentCoreHarness::mount_with_tokens(Some(crate::theme::nsh::default_tokens()), || {
                let mut w = plate();
                plan(&mut w, "22.4");
                assert!(!w.agent_open);
                let (_, volume) = w.task_result(1).unwrap();
                let delta = std::f64::consts::PI * (10.5 * 10.5 - 11.2 * 11.2) * 6.;
                assert!((volume.unwrap() - delta).abs() < 1e-5);
                assert_eq!(w.session().parameters()["bore"], "22.4");
                assert!(w.call("ui.agent_undo", json!({"sequence":1})).is_err());
                w.call("doc.set_parameter", json!({"name":"thickness","expr":"8"}))
                    .unwrap();
                let state = std::rc::Rc::new(std::cell::RefCell::new(w));
                (
                    crate::shell_nsh::workbench(state.clone(), signal(0), view()),
                    state,
                )
            });
        let press = |h: &mut AgentCoreHarness, name: &str| {
            let result = h.act(&[AgentStep::new(format!("cadio.{name}"), "press")]);
            assert!(result[0].ok, "{result:?}");
        };
        press(&mut harness, "workspace:history_panel");
        press(&mut harness, "focus:history:tab:agent");
        let undo = state.borrow().session().undo_depth();
        let camera = *state.borrow().session().view().camera();
        let selection = state.borrow().session().view().selection().picks().to_vec();
        let revision = state.borrow().session().revision();
        press(&mut harness, "agent:before:1");
        {
            let w = state.borrow();
            assert_eq!(w.previewed_task(), Some(1));
            assert!(w.current_handles().is_empty());
            let bore = w.review().rollback_preview.as_ref().unwrap().bore.unwrap();
            assert!((bore.diameter - 21.).abs() < 1e-4);
            assert_eq!(w.comparison_bore(), Some((1, 22.4)));
            assert_eq!(w.session().revision(), revision);
            assert_eq!(w.session().undo_depth(), undo);
            assert_eq!(w.session().parameters()["bore"], "22.4");
            assert_eq!(w.session().parameters()["thickness"], "8");
            let scene = crate::shell_nsh::viewport::displayed_scene(&w);
            assert!(
                scene[0]
                    .bands
                    .iter()
                    .any(|b| (b.low_radius - 10.5).abs() < 1e-4)
            );
            let b = scene[0].bounds().unwrap();
            assert!((b.max.z - b.min.z - 8.).abs() < 1e-4);
        }
        press(&mut harness, "agent:current:1");
        assert_eq!(state.borrow().previewed_task(), None);
        assert_eq!(*state.borrow().session().view().camera(), camera);
        assert_eq!(
            state.borrow().session().view().selection().picks(),
            selection
        );
        press(&mut harness, "agent:restore:1");
        let mut w = state.borrow_mut();
        assert_eq!(w.session().parameters()["bore"], "21");
        assert_eq!(w.session().parameters()["thickness"], "8");
        let expected = (46. * 46. - std::f64::consts::PI * 10.5 * 10.5) * 8.;
        assert!((w.session().features()[0].volume().unwrap() - expected).abs() < 1e-5);
        assert_eq!(w.session().undo_depth(), undo + 1);
        w.call("doc.undo", json!({})).unwrap();
        assert_eq!(w.session().parameters()["bore"], "22.4");
        assert_eq!(w.session().parameters()["thickness"], "8");
    }

    #[test]
    fn stale_controls_other_tabs_and_conflicting_edits_cannot_restore() {
        let mut w = plate();
        plan(&mut w, "22.4");
        let old = w.session().revision();
        assert!(w.workspace_action("workspace:history_panel"));
        assert!(w.workspace_action("focus:history:tab:agent"));
        w.compare_task(1, old, true).unwrap();
        assert_eq!(w.previewed_task(), Some(1));
        w.call("ui.new_tab", json!({})).unwrap();
        assert!(w.restore_task(1, w.session().revision()).is_err());
        w.call("ui.switch_tab", json!({"index":0})).unwrap();
        assert_eq!(w.previewed_task(), None);
        w.compare_task(1, old, true).unwrap();
        w.call("doc.set_parameter", json!({"name":"thickness","expr":"8"}))
            .unwrap();
        assert_eq!(w.previewed_task(), None);
        assert!(w.compare_task(1, old, true).is_err());
        assert!(w.restore_task(1, old).is_err());
        w.call("doc.set_parameter", json!({"name":"bore","expr":"23"}))
            .unwrap();
        let revision = w.session().revision();
        assert!(
            w.restore_task(1, revision)
                .unwrap_err()
                .to_string()
                .contains("bore changed")
        );
        assert_eq!(w.session().revision(), revision);
        assert_eq!(w.session().parameters()["bore"], "23");
    }

    #[test]
    fn a_returned_plan_failure_surfaces_even_when_the_transport_succeeded() {
        let mut w = plate();
        plan(&mut w, "missing_parameter");
        assert!(w.agent_open);
        assert!(w.failed_plans[&1].contains("rolled back"));
        assert!(w.restore_label(1).is_none());
        assert_eq!(w.session().parameters()["bore"], "21");
    }
}
