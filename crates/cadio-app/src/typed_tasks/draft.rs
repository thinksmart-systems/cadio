use super::*;
impl TypedTasks {
    pub(super) fn apply_begin_draft(
        &mut self,
        host: &mut impl Host,
        params: &Value,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::BeginDraftParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid draft task params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.draft_task = None;
            let info = crate::session::builtin::BeginDraftInfo {
                active: false,
                id: None,
                faces: Vec::new(),
                neutral_plane: parsed.neutral_plane.unwrap_or_else(|| "xy".to_owned()),
                pull_direction: parsed.pull_direction.unwrap_or_else(|| "z".to_owned()),
                angle_degrees: parsed.angle_degrees.unwrap_or(5.0),
                committed: false,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if let Some(angle) = parsed.angle_degrees
            && (!angle.is_finite() || angle <= 0.0 || angle >= 45.0)
        {
            return Err(crate::session::CommandError::Refused(
                "draft angle_degrees must be in (0, 45) degrees".to_owned(),
            ));
        }
        if self.draft_task.is_none() {
            self.replace_task(host);
            let id = host.default_task_body_id();
            let picked = id
                .as_deref()
                .map(|target| host.session().selected_body_faces(target))
                .unwrap_or_default();
            self.draft_task = Some(DraftTaskState {
                id,
                faces: picked,
                neutral_plane: "xy".to_owned(),
                pull_direction: "z".to_owned(),
                angle_degrees: parsed.angle_degrees.unwrap_or(5.0),
            });
        }
        if let Some(state) = self.draft_task.as_mut() {
            if let Some(id) = parsed.id.filter(|s| !s.trim().is_empty()) {
                if state.id.as_deref() != Some(id.as_str()) {
                    state.faces = host.session().selected_body_faces(&id);
                }
                state.id = Some(id);
            }
            if let Some(faces) = parsed.faces {
                state.faces = faces;
            }
            if let Some(plane) = parsed.neutral_plane.filter(|s| !s.trim().is_empty()) {
                state.neutral_plane = plane;
            }
            if let Some(dir) = parsed.pull_direction.filter(|s| !s.trim().is_empty()) {
                state.pull_direction = dir;
            }
            if let Some(angle) = parsed.angle_degrees {
                state.angle_degrees = angle;
            }
        }
        if parsed.commit {
            let state = self.draft_task.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active draft task".to_owned())
            })?;
            let id = state
                .id
                .or_else(|| host.default_task_body_id())
                .ok_or_else(|| {
                    crate::session::CommandError::Refused(
                        "create or select a solid body before drafting".to_owned(),
                    )
                })?;
            let draft_params = json!({
                "id": id,
                "faces": state.faces,
                "neutral_plane": state.neutral_plane,
                "pull_direction": state.pull_direction,
                "angle_degrees": state.angle_degrees,
            });
            host.run(cadio_model::commands::DRAFT, draft_params)?;
            self.draft_task = None;
            let info = crate::session::builtin::BeginDraftInfo {
                active: false,
                id: Some(id),
                faces: state.faces,
                neutral_plane: state.neutral_plane,
                pull_direction: state.pull_direction,
                angle_degrees: state.angle_degrees,
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }
        let info = self
            .draft_task
            .as_ref()
            .ok_or_else(|| CommandError::Refused("draft task not initialized".to_owned()))?
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }
}
