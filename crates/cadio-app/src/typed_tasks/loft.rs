use super::*;
impl TypedTasks {
    pub(super) fn apply_begin_loft(
        &mut self,
        host: &mut impl Host,
        params: &Value,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::BeginLoftParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid loft task params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.loft_task = None;
            let info = crate::session::builtin::BeginLoftInfo {
                active: false,
                ..Default::default()
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if let Some(m) = parsed.start_magnitude
            && (!m.is_finite() || m <= 0.0)
        {
            return Err(crate::session::CommandError::Refused(
                "loft start_magnitude must be positive and finite".to_owned(),
            ));
        }
        if let Some(m) = parsed.end_magnitude
            && (!m.is_finite() || m <= 0.0)
        {
            return Err(crate::session::CommandError::Refused(
                "loft end_magnitude must be positive and finite".to_owned(),
            ));
        }
        if self.loft_task.is_none() {
            self.replace_task(host);
            let initial_sections = host
                .session()
                .selected_feature_ids()
                .into_iter()
                .filter(|sid| host.is_loft_section_feature(sid))
                .collect::<Vec<_>>();
            self.loft_task = Some(LoftTaskState {
                sections: initial_sections,
                start_tangent: parsed.start_tangent.clone(),
                end_tangent: parsed.end_tangent.clone(),
                start_magnitude: parsed.start_magnitude.unwrap_or(1.0),
                end_magnitude: parsed.end_magnitude.unwrap_or(1.0),
                name: parsed.name.clone(),
            });
        }
        if let Some(state) = self.loft_task.as_mut() {
            if let Some(sections) = parsed.sections {
                state.sections = sections;
            }
            if let Some(dir) = parsed.start_tangent {
                state.start_tangent = match &dir {
                    cadio_model::commands::DirectionRef::Named(s) if s.trim().is_empty() => None,
                    _ => Some(dir),
                };
            }
            if let Some(dir) = parsed.end_tangent {
                state.end_tangent = match &dir {
                    cadio_model::commands::DirectionRef::Named(s) if s.trim().is_empty() => None,
                    _ => Some(dir),
                };
            }
            if let Some(m) = parsed.start_magnitude {
                state.start_magnitude = m;
            }
            if let Some(m) = parsed.end_magnitude {
                state.end_magnitude = m;
            }
            if let Some(name) = parsed.name {
                state.name = if name.trim().is_empty() {
                    None
                } else {
                    Some(name)
                };
            }
        }
        if parsed.commit {
            let state = self.loft_task.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active loft task".to_owned())
            })?;
            let section_specs: Vec<Value> = state
                .sections
                .iter()
                .map(|feature| json!({ "feature": feature }))
                .collect();
            let mut loft_params = json!({
                "sections": section_specs,
            });
            if let Some(dir) = &state.start_tangent {
                loft_params["start_tangent"] = json!(dir);
            }
            if let Some(dir) = &state.end_tangent {
                loft_params["end_tangent"] = json!(dir);
            }
            if (state.start_magnitude - 1.0).abs() > f64::EPSILON {
                loft_params["start_magnitude"] = json!(state.start_magnitude);
            }
            if (state.end_magnitude - 1.0).abs() > f64::EPSILON {
                loft_params["end_magnitude"] = json!(state.end_magnitude);
            }
            if let Some(name) = &state.name {
                loft_params["name"] = json!(name);
            }
            host.run(cadio_model::commands::LOFT, loft_params)?;
            self.loft_task = None;
            let info = crate::session::builtin::BeginLoftInfo {
                active: false,
                sections: state.sections,
                start_tangent: state.start_tangent,
                end_tangent: state.end_tangent,
                start_magnitude: Some(state.start_magnitude),
                end_magnitude: Some(state.end_magnitude),
                name: state.name,
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }
        let info = self
            .loft_task
            .as_ref()
            .ok_or_else(|| CommandError::Refused("loft task not initialized".to_owned()))?
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }
}
