use super::*;
impl TypedTasks {
    pub(super) fn apply_begin_pattern(
        &mut self,
        host: &mut impl Host,
        params: &Value,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::BeginPatternParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid pattern task params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.pattern_task = None;
            let info = crate::session::builtin::BeginPatternInfo {
                active: false,
                mode: parsed.mode.unwrap_or_default(),
                definition: None,
                axis: parsed.axis.unwrap_or_default(),
                count: parsed.count.unwrap_or(3),
                spacing: parsed.spacing.unwrap_or(25.0),
                angle_degrees: parsed.angle_degrees.unwrap_or(360.0),
                committed: false,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if let Some(count) = parsed.count
            && count < 2
        {
            return Err(crate::session::CommandError::Refused(
                "pattern count must be at least 2".to_owned(),
            ));
        }
        if let Some(spacing) = parsed.spacing
            && (!spacing.is_finite() || spacing <= 0.0)
        {
            return Err(crate::session::CommandError::Refused(
                "pattern spacing must be positive and finite".to_owned(),
            ));
        }
        if let Some(angle) = parsed.angle_degrees
            && (!angle.is_finite() || angle.abs() <= 1e-9)
        {
            return Err(crate::session::CommandError::Refused(
                "pattern angle_degrees must be non-zero and finite".to_owned(),
            ));
        }

        if self.pattern_task.is_none() {
            self.replace_task(host);
            let mode = parsed.mode.unwrap_or_default();
            let default_axis = match mode {
                crate::session::builtin::PatternMode::Linear => {
                    crate::session::builtin::PatternAxis::X
                }
                crate::session::builtin::PatternMode::Circular => {
                    crate::session::builtin::PatternAxis::Z
                }
            };
            self.pattern_task = Some(PatternTaskState {
                mode,
                definition: host.default_task_body_id(),
                axis: parsed.axis.unwrap_or(default_axis),
                count: parsed.count.unwrap_or(3),
                spacing: parsed.spacing.unwrap_or(25.0),
                angle_degrees: parsed.angle_degrees.unwrap_or(360.0),
            });
        } else if let Some(state) = self.pattern_task.as_mut() {
            if let Some(mode) = parsed.mode {
                state.mode = mode;
            } else if parsed.toggle_mode {
                state.mode = match state.mode {
                    crate::session::builtin::PatternMode::Linear => {
                        if state.axis == crate::session::builtin::PatternAxis::X {
                            state.axis = crate::session::builtin::PatternAxis::Z;
                        }
                        crate::session::builtin::PatternMode::Circular
                    }
                    crate::session::builtin::PatternMode::Circular => {
                        if state.axis == crate::session::builtin::PatternAxis::Z {
                            state.axis = crate::session::builtin::PatternAxis::X;
                        }
                        crate::session::builtin::PatternMode::Linear
                    }
                };
            }
            if let Some(def) = parsed.definition.filter(|s| !s.trim().is_empty()) {
                state.definition = Some(def);
            }
            if let Some(axis) = parsed.axis {
                state.axis = axis;
            }
            if let Some(count) = parsed.count {
                state.count = count;
            }
            if let Some(spacing) = parsed.spacing {
                state.spacing = spacing;
            }
            if let Some(angle) = parsed.angle_degrees {
                state.angle_degrees = angle;
            }
        }

        if parsed.commit {
            let state = self.pattern_task.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active pattern task".to_owned())
            })?;
            let definition = state
                .definition
                .or_else(|| host.default_task_body_id())
                .ok_or_else(|| {
                    crate::session::CommandError::Refused(
                        "create or select a solid body before patterning".to_owned(),
                    )
                })?;
            match state.mode {
                crate::session::builtin::PatternMode::Linear => {
                    host.run(
                        cadio_model::commands::PATTERN_LINEAR,
                        json!({
                            "definition": definition,
                            "direction": state.axis.vector(),
                            "count": state.count,
                            "spacing": state.spacing,
                        }),
                    )?;
                }
                crate::session::builtin::PatternMode::Circular => {
                    host.run(
                        cadio_model::commands::PATTERN_CIRCULAR,
                        json!({
                            "definition": definition,
                            "origin": [0.0, 0.0, 0.0],
                            "axis": state.axis.vector(),
                            "count": state.count,
                            "angle_degrees": state.angle_degrees,
                        }),
                    )?;
                }
            }
            self.pattern_task = None;
            let info = crate::session::builtin::BeginPatternInfo {
                active: false,
                mode: state.mode,
                definition: Some(definition),
                axis: state.axis,
                count: state.count,
                spacing: state.spacing,
                angle_degrees: state.angle_degrees,
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }

        let info = self
            .pattern_task
            .as_ref()
            .ok_or_else(|| CommandError::Refused("pattern task not initialized".to_owned()))?
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }
}
