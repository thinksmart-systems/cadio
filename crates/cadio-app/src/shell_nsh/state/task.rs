//! Task previews evaluate geometric commands in a scratch session.
use super::*;
use crate::session::params::{TaskFieldKind, task_fields};
use crate::typed_tasks::preview_tone;
use cadio_viewer::SceneEntity;

pub(super) fn fillet_edge_fields(command: &str) -> &'static [&'static str] {
    match command {
        cadio_model::commands::FILLET => &["edges", "edge_ids", "seed_edge"],
        cadio_model::commands::FILLET_VARIABLE => &["edge", "edge_id", "edges", "edge_ids"],
        _ => &[],
    }
}

impl Task {
    pub(in crate::shell_nsh) fn input_value(&self, key: &str) -> String {
        if let Some(text) = self.number_drafts.get(key) {
            return text.clone();
        }
        match self.params.get(key) {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(text)) => text.clone(),
            Some(value) => value.to_string(),
        }
    }
}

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
    pub(super) fn refresh_active_preview(&mut self) -> Result<(), CommandError> {
        // A partial joint value keeps the editor open but clears its scene.
        // Changing the view must not bring back the last valid placement.
        if let Some((joint, value)) = self.mate_preview.clone()
            && self.task_scene.is_some()
        {
            self.preview_joint(&joint, value)?;
        } else if self.task.is_some() {
            self.refresh_task_scene();
        } else if self.typed.active().is_some() {
            self.refresh_typed_preview();
        }
        Ok(())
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
                self.task_scene = Some(self.session().preview_scene(&scratch));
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
        let selectors = fillet_edge_fields(&task.command);
        let retarget = task.params["id"].as_str() != Some(id);
        let fillet_edges = (slot == "id" && !selectors.is_empty()).then(|| {
            // General blend modes address body edges. Plain fillet addresses
            // the legacy vertical-edge list.
            let general = task.command == cadio_model::commands::FILLET_VARIABLE
                || task.params["continuity"] == "g2"
                || task.params["tangent_chain"] == true
                || !task.params["chordal_width"].is_null()
                || !task.params["overflow_mode"].is_null()
                || (!retarget
                    && (!task.params["keep_edges"].is_null()
                        || !task.params["keep_edge_ids"].is_null()));
            if general {
                self.session().selected_body_edges(id)
            } else {
                self.session()
                    .selected_vertical_edges(id)
                    .unwrap_or_default()
            }
        });
        let Some(task) = self.task.as_mut() else {
            return;
        };
        if let Some(edges) = fillet_edges
            && (!edges.is_empty() || retarget)
            && let Some(params) = task.params.as_object_mut()
        {
            for &field in selectors {
                params.remove(field);
            }
            if retarget {
                params.remove("keep_edges");
                params.remove("keep_edge_ids");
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
            if p.clear
                && let Some(params) = task.params.as_object_mut()
            {
                params.remove(&p.key);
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
