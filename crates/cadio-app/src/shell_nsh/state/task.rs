//! Task previews evaluate geometric commands in a scratch session.
use super::*;
use crate::session::params::{TaskFieldKind, task_fields};
use crate::typed_tasks::preview_tone;
use cadio_viewer::SceneEntity;

pub(super) const VARIABLE_FILLET_EDGE_FIELDS: [&str; 4] = ["edge", "edge_id", "edges", "edge_ids"];

impl Workbench {
    pub(in crate::shell_nsh) fn task_owns_pending(&self) -> bool {
        self.task.as_ref().is_some_and(|task| task.live_preview)
    }

    pub fn task_preview_scene(&self) -> Option<&[SceneEntity]> {
        self.task_scene.as_deref()
    }
    pub(in crate::shell_nsh) fn task_generation(&self) -> u64 {
        self.task_generation
    }
    pub(super) fn clear_task_scene(&mut self) {
        self.typed_preview_error = None;
        if self.task_scene.take().is_some() {
            self.task_generation = self.task_generation.wrapping_add(1);
        }
    }
    pub(super) fn refresh_task_scene(&mut self) {
        self.clear_task_scene();
        let Some(task) = &self.task else { return };
        if task.live_preview
            || !task.preview
            || !task.invalid_fields.is_empty()
            || preview_tone(&task.command, &task.params).is_none()
        {
            return;
        }
        let mut scratch = self.session().clone_document();
        // The geometry allowlist excludes file I/O, scripts, agent and shell commands.
        match self.registry.call(
            &task.command,
            task.params.clone(),
            &mut scratch,
            &self.command_snapshot(),
        ) {
            Ok(_) => {
                self.task_scene = Some(scratch.scene());
                self.task_generation = self.task_generation.wrapping_add(1);
            }
            Err(e) => {
                self.status = e.to_string();
            }
        }
    }
    pub(super) fn entity_slots(registry: &Registry, id: &str, params: &Value) -> Vec<String> {
        task_fields(registry, id, params)
            .into_iter()
            .filter(|f| {
                matches!(
                    f.kind,
                    TaskFieldKind::Entity { .. } | TaskFieldKind::EntityList
                )
            })
            .map(|f| f.key)
            .collect()
    }
    pub(super) fn sync_task_slot(&mut self) {
        let Some(task) = self.task.as_ref() else {
            return;
        };
        let Some(slot) = task.active_slot.clone() else {
            return;
        };
        let selected = self.session().selected_feature_ids();
        let Some(id) = selected.last() else { return };
        let keys = Self::entity_slots(&self.registry, &task.command, &task.params);
        let Some(pos) = keys.iter().position(|k| k == &slot) else {
            return;
        };
        let list = task_fields(&self.registry, &task.command, &task.params)
            .iter()
            .any(|f| f.key == slot && matches!(f.kind, TaskFieldKind::EntityList));
        let fillet_edges = (task.command == cadio_model::commands::FILLET_VARIABLE && slot == "id")
            .then(|| self.session().selected_body_edges(id));
        let task = self.task.as_mut().unwrap();
        if let Some(edges) = fillet_edges
            && (!edges.is_empty() || task.params["id"].as_str() != Some(id))
        {
            let params = task.params.as_object_mut().unwrap();
            for field in VARIABLE_FILLET_EDGE_FIELDS {
                params.remove(field);
            }
            if !edges.is_empty() {
                params.insert("edges".into(), json!(edges));
            }
        }
        task.params[&slot] = if list { json!(selected) } else { json!(id) };
        task.active_slot = Some(keys[(pos + 1) % keys.len()].clone());
        self.refresh_task_scene();
    }
    pub(super) fn task_option(
        &mut self,
        id: &str,
        params: Value,
    ) -> Result<CallOutcome, CommandError> {
        let task = self
            .task
            .as_mut()
            .ok_or_else(|| refusal("no task is open"))?;
        if id == "ui.task_slot" {
            let p: builtin::TaskSlotParams = parsed(params)?;
            let fields = Self::entity_slots(&self.registry, &task.command, &task.params);
            if !fields.contains(&p.key) {
                return Err(refusal(format!("no selection slot named {}", p.key)));
            }
            if p.clear {
                task.params.as_object_mut().unwrap().remove(&p.key);
            }
            task.active_slot = Some(p.key);
            let command = task.command.clone();
            self.refresh_task_scene();
            return Ok(done(json!({"open":true,"command":command})));
        }
        let p: builtin::TaskPreviewParams = parsed(params)?;
        let enabled = p.enabled.unwrap_or(!task.preview);
        if enabled != task.preview {
            task.preview = enabled;
            let primitive = matches!(
                task.command.as_str(),
                "doc.create_body" | "doc.create_cylinder"
            );
            if primitive {
                task.live_preview = enabled;
                let tab = &mut self.tabs[self.active];
                if enabled {
                    tab.session
                        .begin_command(&task.command, task.params.clone())
                        .map_err(refusal)?;
                } else {
                    tab.session.cancel_pending();
                }
            }
            self.refresh_task_scene();
        }
        Ok(done(json!({"open":enabled})))
    }
}
