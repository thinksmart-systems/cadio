use super::*;
use crate::typed_tasks::{Host, TypedTasks};

impl Host for (&mut Workbench, Option<&Policy>) {
    fn session_mut(&mut self) -> &mut Session {
        self.0.session_mut()
    }
    fn session(&self) -> &Session {
        self.0.session()
    }
    fn run(&mut self, id: &str, params: Value) -> Result<CallOutcome, CommandError> {
        self.0.dispatch(id, params, self.1)
    }
    fn clear_other_tasks(&mut self) {
        self.0.dismiss_for_task();
    }
}

struct Preview<'a> {
    session: Session,
    registry: &'a Registry,
    ui: UiSnapshot,
}
impl Host for Preview<'_> {
    fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }
    fn session(&self) -> &Session {
        &self.session
    }
    fn run(&mut self, id: &str, params: Value) -> Result<CallOutcome, CommandError> {
        self.registry.call(id, params, &mut self.session, &self.ui)
    }
    fn clear_other_tasks(&mut self) {}
}
impl Workbench {
    /// Text can be incomplete while the user types. It must never expose
    /// the last successful preview as a committable result.
    pub(in crate::shell_nsh) fn edit_typed_field(
        &mut self,
        id: &str,
        key: &str,
        text: &str,
        expects_string: bool,
    ) {
        let Some((active, info)) = self.typed.active() else {
            return;
        };
        if active != id {
            return;
        }
        // An empty optional label or direction removes the constraint. Empty
        // selectors would fall back to the previous pick and must still fail.
        let tangent = id == "ui.begin_loft" && matches!(key, "start_tangent" | "end_tangent");
        let value = if expects_string || (!tangent && info[key].is_string()) {
            Value::String(text.into())
        } else {
            serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.into()))
        };
        let result = if key == "kind"
            && let Some(wizard) = &self.typed.mate_wizard
            && wizard.kind.scalar_value().is_some()
        {
            value
                .as_f64()
                .and_then(|n| wizard.kind.with_scalar_value(n).ok())
                .ok_or_else(|| refusal("enter a finite number"))
                .and_then(|kind| self.typed_command(id, json!({"kind":kind}), None))
        } else if info[key].is_number() && !value.is_number() {
            Err(refusal("enter a finite number"))
        } else if value.is_null() || (text.trim().is_empty() && key != "name" && !tangent) {
            Err(refusal("enter a value"))
        } else {
            self.typed_command(id, json!({key:value}), None)
        };
        let error = result.err().map(|err| format!("{key}: {err}"));
        if error.is_some() {
            self.clear_task_scene();
            self.typed_preview_error = error.clone();
        }
        if error.is_some() || value.is_number() {
            self.typed.inputs.insert(
                key.into(),
                crate::typed_tasks::FieldDraft {
                    text: text.into(),
                    error,
                },
            );
        }
    }

    fn invalid_input(&self) -> Option<&str> {
        self.typed
            .inputs
            .values()
            .find_map(|draft| draft.error.as_deref())
    }

    pub(super) fn typed_command(
        &mut self,
        id: &str,
        params: Value,
        policy: Option<&Policy>,
    ) -> Result<CallOutcome, CommandError> {
        let ui = self.command_snapshot();
        // Validate the documented headless parameter/result contract before running the editing card.
        self.registry
            .call(id, params.clone(), &mut self.tabs[self.active].session, &ui)?;
        if params["commit"] == true
            && let Some(error) = self.invalid_input()
        {
            return Err(refusal(error));
        }
        let mut pending = std::mem::take(&mut self.typed);
        let retarget = params["id"].as_str().is_some_and(|target| {
            !target.trim().is_empty()
                && pending
                    .active()
                    .is_some_and(|(_, info)| info["id"] != target)
        });
        let out = pending.run(&mut (&mut *self, policy), id, &params);
        if out.is_ok() {
            let card = &mut self.tabs[self.active].refusal;
            if card.as_ref().is_some_and(|failure| failure.command == id)
                && params.as_object().is_some_and(|p| !p.is_empty())
            {
                *card = None;
            }
            if params["cancel"] == true || params["commit"] == true {
                pending.inputs.clear();
            } else {
                if pending.active().is_some() && self.workspace.focus {
                    self.close_focus_popovers();
                }
                pending.inputs.retain(|key, _| {
                    // Subentity indices belong to a body. Keep independent
                    // dimensions, including any unfinished numeric input.
                    if retarget
                        && matches!(key.as_str(), "faces" | "edges" | "seed_edge" | "face_a")
                    {
                        return false;
                    }
                    if params.get(key).is_some()
                        || params["mode"]
                            .as_str()
                            .is_some_and(|mode| !crate::typed_tasks::field_in_mode(id, mode, key))
                    {
                        return false;
                    }
                    // A whole-vector update supersedes all axis drafts. An axis edit
                    // supersedes the vector draft, but keeps unfinished sibling axes.
                    match (id, key.as_str()) {
                        ("ui.begin_push_pull", "dx" | "dy" | "dz") => {
                            params.get("translation").is_none()
                        }
                        ("ui.begin_push_pull", "translation") => ["dx", "dy", "dz"]
                            .iter()
                            .all(|axis| params.get(axis).is_none()),
                        _ => true,
                    }
                });
            }
        }
        self.typed = pending;
        if id == "ui.mate_wizard"
            && params["commit"] == true
            && let Ok(ref committed) = out
            && matches!(
                committed.result["kind"]["kind"].as_str(),
                Some("revolute" | "slider")
            )
            && let Some(child_entity) = committed.result["child_entity"].as_str()
        {
            // Select the mated child body so its 3D Revolute/Slider drag gizmo appears
            // immediately for direct mouse dragging without an extra round-trip to Parts.
            let _ = self.dispatch(
                "select.entity",
                json!({"entity": child_entity, "additive": false}),
                policy,
            );
        }
        self.refresh_typed_preview();
        if id == "ui.mate_wizard"
            && let Err(ref error) = out
        {
            self.typed_preview_error = Some(error.to_string());
        }
        out
    }
    pub(super) fn refresh_typed_preview(&mut self) {
        self.clear_task_scene();
        if let Some(error) = self.invalid_input() {
            self.typed_preview_error = Some(error.to_owned());
            return;
        }
        let Some((name, _)) = self.typed.active() else {
            return;
        };
        if matches!(name, "ui.config_draft" | "ui.mate_wizard") {
            return;
        }
        let mut host = Preview {
            session: self.session().clone_document(),
            registry: &self.registry,
            ui: self.command_snapshot(),
        };
        // Each state already knows its exact commit operation. Evaluating the same operation in an
        // unrecorded copy gives the viewport current geometry without changing the document or undo.
        match self
            .typed
            .clone()
            .run(&mut host, name, &json!({"commit":true}))
        {
            Ok(_) => {
                self.task_scene = Some(self.session().preview_scene(&host.session));
                self.task_generation = self.task_generation.wrapping_add(1);
            }
            Err(error) => self.typed_preview_error = Some(error.to_string()),
        }
    }
    pub(super) fn clear_typed(&mut self) -> Option<&'static str> {
        let (id, _) = self.typed.active()?;
        self.typed
            .cancel_mate_wizard(&mut self.tabs[self.active].session);
        self.typed = TypedTasks::default();
        self.clear_task_scene();
        Some(match id {
            "ui.mate_wizard" => "mate_wizard",
            "ui.config_draft" => "config_draft",
            "ui.begin_pattern" => "pattern_task",
            "ui.begin_mirror" => "mirror_task",
            "ui.begin_chamfer" => "chamfer_task",
            "ui.begin_loft" => "loft_task",
            "ui.begin_push_pull" => "push_pull_task",
            "ui.begin_draft" => "draft_task",
            _ => "task",
        })
    }
}

impl Workbench {
    pub(super) fn mate_preview_command(
        &mut self,
        params: Value,
    ) -> Result<CallOutcome, CommandError> {
        let p: builtin::MatePreviewParams = parsed(params.clone())?;
        let ui = self.command_snapshot();
        let out = self.registry.call(
            "ui.mate_preview",
            params,
            &mut self.tabs[self.active].session,
            &ui,
        )?;
        self.clear_task_scene();
        self.mate_input = None;
        let card = &mut self.tabs[self.active].refusal;
        if card
            .as_ref()
            .is_some_and(|failure| failure.command == "ui.mate_preview")
        {
            *card = None;
        }
        if p.cancel || p.commit {
            self.mate_preview = None;
        } else if let Some(value) = p.value {
            self.preview_joint(&p.id, value)?;
            self.mate_preview = Some((p.id, value));
        }
        Ok(out)
    }

    pub(super) fn preview_joint(&mut self, id: &str, value: f64) -> Result<(), CommandError> {
        let map = self
            .session()
            .preview_mate_value(id, value)
            .map_err(refusal)?
            .placements
            .into_iter()
            .map(|(id, p)| {
                (
                    id,
                    crate::session::Placement::from_degrees(p.x, p.y, p.z, p.spin, p.tilt, p.roll),
                )
            })
            .collect();
        self.task_scene = Some(self.session().scene_with_placement_overrides(&map));
        self.task_generation = self.task_generation.wrapping_add(1);
        Ok(())
    }
    /// Keep edge identity from the GPU frame's companion edge query. Re-running select.at
    /// here could pick a different occurrence from an already advanced camera or assembly.
    pub(in crate::shell_nsh) fn select_frame_edge(
        &mut self,
        pick: cadio_viewer::Pick,
        click: Option<bool>,
    ) -> Result<(), CommandError> {
        let selection = self.session_mut().view_mut().selection_mut();
        selection.hover(Some(pick));
        if let Some(additive) = click {
            selection.click(additive);
            self.finish_selection(true, sdk_agent::active_sdk_policy().as_deref())?;
        }
        Ok(())
    }

    pub(super) fn finish_selection(
        &mut self,
        pointer: bool,
        policy: Option<&Policy>,
    ) -> Result<(), CommandError> {
        if pointer {
            self.typed_pick(policy)?;
        }
        if !self.session().view().selection().picks().is_empty() {
            self.focus_create = false;
        }
        self.sync_gizmo_selection();
        self.sync_typed_selection(policy)?;
        self.sync_task_slot();
        Ok(())
    }

    fn typed_pick(&mut self, policy: Option<&Policy>) -> Result<(), CommandError> {
        let Some(w) = self.typed.mate_wizard.as_ref() else {
            return Ok(());
        };
        let Some(hit) = self
            .session()
            .view()
            .selection()
            .picks()
            .iter()
            .rev()
            .find(|p| p.kind == cadio_viewer::PickKind::Face)
        else {
            return Ok(());
        };
        let entity = hit.entity.to_string();
        let params = if let Some((parent, _, _)) = &w.parent {
            if parent == &entity {
                return Err(refusal("choose a face on a different occurrence"));
            }
            json!({"child_entity":entity,"child_face":hit.index})
        } else {
            json!({"parent_entity":entity,"parent_face":hit.index})
        };
        self.typed_command("ui.mate_wizard", params, policy)?;
        Ok(())
    }

    pub(super) fn sync_typed_selection(
        &mut self,
        policy: Option<&Policy>,
    ) -> Result<(), CommandError> {
        let (command, current_id, field) = if let Some(task) = &self.typed.chamfer_task {
            ("ui.begin_chamfer", task.id.as_deref(), "edges")
        } else if let Some(task) = &self.typed.draft_task {
            ("ui.begin_draft", task.id.as_deref(), "faces")
        } else if let Some(task) = &self.typed.push_pull_task {
            ("ui.begin_push_pull", task.id.as_deref(), "faces")
        } else {
            return Ok(());
        };
        let session = self.session();
        let Some(id) = session.selected_feature_id() else {
            return Ok(());
        };
        if !session
            .computed_features()
            .iter()
            .any(|f| f.id == id && f.body.is_some() && !f.suppressed)
        {
            return Ok(());
        }
        let indices = if field == "edges" {
            session.selected_body_edges(id)
        } else {
            session.selected_body_faces(id)
        };
        // A body-only selection can retarget the card. On the same body it leaves
        // explicit subentity options intact until a new compatible pick replaces them.
        if indices.is_empty() && current_id == Some(id) {
            return Ok(());
        }

        let mut params = json!({"id": id});
        if field == "edges"
            && let Some(seed) = indices.first()
        {
            params["seed_edge"] = json!(seed);
        }
        params[field] = json!(indices);
        self.typed_command(command, params, policy)?;
        Ok(())
    }
}
