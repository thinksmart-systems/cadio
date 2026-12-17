use super::*;
impl TypedTasks {
    pub(super) fn apply_begin_mirror(
        &mut self,
        host: &mut impl Host,
        params: &Value,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::BeginMirrorParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid mirror task params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.mirror_task = None;
            let info = crate::session::builtin::BeginMirrorInfo {
                active: false,
                id: None,
                name: None,
                plane: parsed.plane.unwrap_or_default(),
                offset: 0.0,
                committed: false,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if let Some(offset) = parsed.offset
            && !offset.is_finite()
        {
            return Err(crate::session::CommandError::Refused(
                "mirror offset must be finite".to_owned(),
            ));
        }

        if self.mirror_task.is_none() {
            self.replace_task(host);
            self.mirror_task = Some(MirrorTaskState {
                id: host.default_task_body_id(),
                plane: crate::session::builtin::MirrorPlaneName::Yz,
                offset: 0.0,
                name: None,
            });
        }
        if let Some(state) = self.mirror_task.as_mut() {
            if let Some(id) = parsed.id.filter(|s| !s.trim().is_empty()) {
                state.id = Some(id);
            }
            if let Some(plane) = parsed.plane {
                state.plane = plane;
            }
            if let Some(offset) = parsed.offset {
                state.offset = if offset == 0.0 { 0.0 } else { offset };
            }
            if let Some(name) = parsed.name {
                state.name = (!name.trim().is_empty()).then_some(name);
            }
        }

        if parsed.commit {
            let state = self.mirror_task.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active mirror task".to_owned())
            })?;
            let source_id = state
                .id
                .or_else(|| host.default_task_body_id())
                .ok_or_else(|| {
                    crate::session::CommandError::Refused(
                        "create or select a solid body before mirroring".to_owned(),
                    )
                })?;
            let normal = state.plane.normal();
            let origin = [
                normal[0] * state.offset,
                normal[1] * state.offset,
                normal[2] * state.offset,
            ];
            let mut mirror_params = json!({
                "id": source_id,
                "plane": state.plane.as_str(),
                "origin": origin,
                "normal": normal,
            });
            if let Some(name) = &state.name {
                mirror_params["name"] = json!(name);
            }
            host.run(cadio_model::commands::MIRROR, mirror_params)?;
            self.mirror_task = None;
            let info = crate::session::builtin::BeginMirrorInfo {
                active: false,
                id: Some(source_id),
                name: state.name,
                plane: state.plane,
                offset: state.offset,
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }

        let info = self
            .mirror_task
            .as_ref()
            .ok_or_else(|| CommandError::Refused("mirror task not initialized".to_owned()))?
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }
}
