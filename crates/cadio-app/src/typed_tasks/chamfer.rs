use super::*;
impl TypedTasks {
    pub(super) fn apply_begin_chamfer(
        &mut self,
        host: &mut impl Host,
        params: &Value,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::BeginChamferParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid chamfer task params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.chamfer_task = None;
            let info = crate::session::builtin::BeginChamferInfo {
                active: false,
                mode: parsed.mode.unwrap_or_default(),
                distance: parsed.distance.unwrap_or(1.5),
                ..Default::default()
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if let Some(distance) = parsed.distance
            && (!distance.is_finite() || distance <= 0.0)
        {
            return Err(crate::session::CommandError::Refused(
                "chamfer distance must be positive and finite".to_owned(),
            ));
        }
        if let Some(d_a) = parsed.distance_a
            && (!d_a.is_finite() || d_a <= 0.0)
        {
            return Err(crate::session::CommandError::Refused(
                "chamfer distance_a must be positive and finite".to_owned(),
            ));
        }
        if let Some(d_b) = parsed.distance_b
            && (!d_b.is_finite() || d_b <= 0.0)
        {
            return Err(crate::session::CommandError::Refused(
                "chamfer distance_b must be positive and finite".to_owned(),
            ));
        }
        if let Some(angle) = parsed.angle
            && (!angle.is_finite() || angle <= 0.0 || angle >= 180.0)
        {
            return Err(crate::session::CommandError::Refused(
                "chamfer angle must be in (0, 180) degrees".to_owned(),
            ));
        }
        if self.chamfer_task.is_none() {
            self.replace_task(host);
            let id = host.default_task_body_id();
            let picked = id
                .as_deref()
                .map(|target| host.session().selected_body_edges(target))
                .unwrap_or_default();
            self.chamfer_task = Some(ChamferTaskState {
                id,
                mode: parsed.mode.unwrap_or_default(),
                edges: picked,
                seed_edge: None,
                tangent_chain: false,
                distance: parsed.distance.unwrap_or(1.5),
                distance_a: parsed.distance_a.unwrap_or(1.5),
                distance_b: parsed.distance_b.unwrap_or(2.5),
                angle: parsed.angle.unwrap_or(45.0),
                face_a: parsed.face_a,
            });
        }
        if let Some(state) = self.chamfer_task.as_mut() {
            if let Some(id) = parsed.id.filter(|s| !s.trim().is_empty()) {
                if state.id.as_deref() != Some(id.as_str()) {
                    state.edges = host.session().selected_body_edges(&id);
                    state.seed_edge = None;
                    state.face_a = None;
                }
                state.id = Some(id);
            }
            if let Some(mode) = parsed.mode {
                state.mode = mode;
            }
            if let Some(edges) = parsed.edges {
                state.edges = edges;
            }
            if let Some(seed_edge) = parsed.seed_edge {
                state.seed_edge = Some(seed_edge);
                if state.edges.is_empty() {
                    state.edges = vec![seed_edge];
                }
            }
            if let Some(tc) = parsed.tangent_chain {
                state.tangent_chain = tc;
                if tc
                    && state.seed_edge.is_none()
                    && let Some(&first) = state.edges.first()
                {
                    state.seed_edge = Some(first);
                }
            }
            if let Some(distance) = parsed.distance {
                state.distance = distance;
            }
            if let Some(d_a) = parsed.distance_a {
                state.distance_a = d_a;
            }
            if let Some(d_b) = parsed.distance_b {
                state.distance_b = d_b;
            }
            if let Some(angle) = parsed.angle {
                state.angle = angle;
            }
            if let Some(face_a) = parsed.face_a {
                state.face_a = Some(face_a);
            }
        }
        if parsed.commit {
            let state = self.chamfer_task.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active chamfer task".to_owned())
            })?;
            let id = state
                .id
                .or_else(|| host.default_task_body_id())
                .ok_or_else(|| {
                    crate::session::CommandError::Refused(
                        "create or select a solid body before chamfering".to_owned(),
                    )
                })?;
            let mut chamfer_params = match state.mode {
                crate::session::builtin::ChamferMode::Symmetric => json!({
                    "id": id,
                    "distance": state.distance,
                    "tangent_chain": state.tangent_chain,
                }),
                crate::session::builtin::ChamferMode::Asymmetric => json!({
                    "id": id,
                    "distance_a": state.distance_a,
                    "distance_b": state.distance_b,
                    "tangent_chain": state.tangent_chain,
                }),
                crate::session::builtin::ChamferMode::DistanceAngle => json!({
                    "id": id,
                    "distance": state.distance,
                    "angle": state.angle,
                    "tangent_chain": state.tangent_chain,
                }),
            };
            if !state.edges.is_empty() {
                chamfer_params["edges"] = json!(state.edges);
            }
            if let Some(seed_edge) = state.seed_edge {
                chamfer_params["seed_edge"] = json!(seed_edge);
            }
            if let Some(face_a) = state.face_a
                && state.mode != crate::session::builtin::ChamferMode::Symmetric
            {
                chamfer_params["face_a"] = json!(face_a);
            }
            host.run(cadio_model::commands::CHAMFER, chamfer_params)?;
            self.chamfer_task = None;
            let info = crate::session::builtin::BeginChamferInfo {
                active: false,
                id: Some(id),
                mode: state.mode,
                edges: state.edges,
                seed_edge: state.seed_edge,
                tangent_chain: state.tangent_chain,
                distance: state.distance,
                distance_a: (state.mode == crate::session::builtin::ChamferMode::Asymmetric)
                    .then_some(state.distance_a),
                distance_b: (state.mode == crate::session::builtin::ChamferMode::Asymmetric)
                    .then_some(state.distance_b),
                angle: (state.mode == crate::session::builtin::ChamferMode::DistanceAngle)
                    .then_some(state.angle),
                face_a: state.face_a,
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }
        let info = self
            .chamfer_task
            .as_ref()
            .ok_or_else(|| CommandError::Refused("chamfer task not initialized".to_owned()))?
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }
}
