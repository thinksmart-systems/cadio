use super::*;
impl TypedTasks {
    pub(super) fn apply_begin_push_pull(
        &mut self,
        host: &mut impl Host,
        params: &Value,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::BeginPushPullParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid push_pull task params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.push_pull_task = None;

            let info = crate::session::builtin::BeginPushPullInfo {
                active: false,
                id: None,
                mode: parsed.mode.unwrap_or_default(),
                faces: Vec::new(),
                distance: parsed.distance.unwrap_or(1.0),
                translation: parsed.translation.unwrap_or([0.0, 0.0, 1.0]),
                committed: false,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if let Some(distance) = parsed.distance
            && !distance.is_finite()
        {
            return Err(crate::session::CommandError::Refused(
                "offset distance must be finite".to_owned(),
            ));
        }
        if let Some(translation) = parsed.translation
            && translation.iter().any(|v| !v.is_finite())
        {
            return Err(crate::session::CommandError::Refused(
                "translation coordinates must be finite".to_owned(),
            ));
        }
        for val in [parsed.dx, parsed.dy, parsed.dz].into_iter().flatten() {
            if !val.is_finite() {
                return Err(crate::session::CommandError::Refused(
                    "translation coordinates must be finite".to_owned(),
                ));
            }
        }
        if self.push_pull_task.is_none() {
            self.replace_task(host);
            let id = host.default_task_body_id();
            let picked = id
                .as_deref()
                .map(|target| {
                    host.session()
                        .selected_body_faces(target)
                        .into_iter()
                        .map(|idx| idx as u64)
                        .collect()
                })
                .unwrap_or_default();
            self.push_pull_task = Some(PushPullTaskState {
                id,
                mode: parsed.mode.unwrap_or_default(),
                faces: picked,
                distance: parsed.distance.unwrap_or(1.0),
                translation: parsed.translation.unwrap_or([0.0, 0.0, 1.0]),
            });
        }
        if let Some(state) = self.push_pull_task.as_mut() {
            if let Some(id) = parsed.id.filter(|s| !s.trim().is_empty()) {
                if state.id.as_deref() != Some(id.as_str()) {
                    state.faces = host
                        .session()
                        .selected_body_faces(&id)
                        .into_iter()
                        .map(|idx| idx as u64)
                        .collect();
                }
                state.id = Some(id);
            }
            if let Some(mode) = parsed.mode {
                state.mode = mode;
            }
            if let Some(faces) = parsed.faces {
                state.faces = faces;
            }
            if let Some(distance) = parsed.distance {
                state.distance = distance;
            }
            if let Some(translation) = parsed.translation {
                state.translation = translation;
            }
            if let Some(dx) = parsed.dx {
                state.translation[0] = dx;
            }
            if let Some(dy) = parsed.dy {
                state.translation[1] = dy;
            }
            if let Some(dz) = parsed.dz {
                state.translation[2] = dz;
            }
        }
        if parsed.commit {
            let state = self.push_pull_task.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active push_pull task".to_owned())
            })?;
            let id = state
                .id
                .or_else(|| host.default_task_body_id())
                .ok_or_else(|| {
                    crate::session::CommandError::Refused(
                        "create or select a solid body before direct editing".to_owned(),
                    )
                })?;
            match state.mode {
                crate::session::builtin::PushPullMode::Offset => {
                    host.run(
                        cadio_model::commands::OFFSET_FACES,
                        json!({
                            "id": id,
                            "faces": state.faces,
                            "distance": state.distance,
                        }),
                    )?;
                }
                crate::session::builtin::PushPullMode::Move => {
                    host.run(
                        cadio_model::commands::MOVE_FACES,
                        json!({
                            "id": id,
                            "faces": state.faces,
                            "translation": state.translation,
                        }),
                    )?;
                }
                crate::session::builtin::PushPullMode::Delete => {
                    host.run(
                        cadio_model::commands::DELETE_FACES,
                        json!({
                            "id": id,
                            "faces": state.faces,
                        }),
                    )?;
                }
            }
            self.push_pull_task = None;

            let info = crate::session::builtin::BeginPushPullInfo {
                active: false,
                id: Some(id),
                mode: state.mode,
                faces: state.faces,
                distance: state.distance,
                translation: state.translation,
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }

        let info = self
            .push_pull_task
            .as_ref()
            .ok_or_else(|| CommandError::Refused("push-pull task not initialized".to_owned()))?
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }
}
