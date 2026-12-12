//! A local restore applies only the recorded parameter delta to the live document.
//! No files, source buffers, snapshots, or unrelated edits are rewound.
use super::*;

type Parameters = BTreeMap<String, String>;
type Changes = BTreeMap<String, (String, String)>;
pub(super) struct Restore {
    changes: Changes,
    bindings: Parameters,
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
        if self.mode() != crate::workspace::Mode::Review || self.session().revision() != revision {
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
        let scene = preview.scene();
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
                &[],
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
        if self.mode() != crate::workspace::Mode::Review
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
