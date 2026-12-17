use super::*;
#[derive(Clone, Debug)]
pub(crate) struct MateWizardState {
    pub id: String,
    pub parent: Option<(String, usize, cadio_model::mate::TopologyAnchor)>,
    pub child: Option<(String, usize, cadio_model::mate::TopologyAnchor)>,
    pub kind: cadio_model::mate::MateKind,
    kind_chosen: bool,
    pub saved_selection: (cadio_viewer::PickFilter, Vec<cadio_viewer::Pick>),
}

impl MateWizardState {
    pub fn step(&self) -> u8 {
        if self.parent.is_none() {
            1
        } else if self.child.is_none() {
            2
        } else {
            3
        }
    }

    pub fn info(&self) -> crate::session::builtin::MateWizardInfo {
        crate::session::builtin::MateWizardInfo {
            active: true,
            step: self.step(),
            id: Some(self.id.clone()),
            parent_entity: self.parent.as_ref().map(|(e, _, _)| e.clone()),
            parent_face: self.parent.as_ref().map(|(_, f, _)| *f),
            child_entity: self.child.as_ref().map(|(e, _, _)| e.clone()),
            child_face: self.child.as_ref().map(|(_, f, _)| *f),
            kind: Some(self.kind.clone()),
            committed: false,
        }
    }
}
fn next_mate_wizard_id(session: &Session) -> String {
    let mut idx = session.mates().len() + 1;
    loop {
        let candidate = format!("mate_{idx}");
        if !session.mates().iter().any(|m| m.id == candidate) {
            return candidate;
        }
        idx += 1;
    }
}

pub(crate) fn face_is_cylindrical(session: &Session, entity: &str, face_index: usize) -> bool {
    session
        .features()
        .iter()
        .find(|f| f.id == entity)
        .and_then(|f| f.body.as_ref())
        .and_then(|b| {
            let face = b
                .shells
                .iter()
                .flat_map(|s| s.faces.iter())
                .nth(face_index)?;
            Some(matches!(
                b.surface(face.surface),
                Some(cadio_model::SurfaceDef::Cylinder { .. })
            ))
        })
        .unwrap_or(false)
}

impl TypedTasks {
    pub(crate) fn cancel_mate_wizard(&mut self, session: &mut Session) -> bool {
        let Some(w) = self.mate_wizard.take() else {
            return false;
        };
        let (filter, picks) = w.saved_selection;
        let valid: Vec<_> = picks
            .into_iter()
            .filter(|p| {
                filter.allows(p.kind)
                    && session
                        .features()
                        .iter()
                        .any(|f| !f.suppressed && !f.hidden && f.id == p.entity.to_string())
            })
            .collect();
        let sel = session.view_mut().selection_mut();
        sel.hover(None);
        sel.click(false);
        sel.set_filter(filter);
        sel.apply_box(valid, false);
        true
    }
    pub(super) fn apply_mate_wizard(
        &mut self,
        host: &mut impl Host,
        params: &Value,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::MateWizardParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!("invalid wizard params: {err}"))
            })?;
        if parsed.cancel {
            self.cancel_mate_wizard(host.session_mut());
            let info = crate::session::builtin::MateWizardInfo {
                active: false,
                step: 0,
                id: None,
                parent_entity: None,
                parent_face: None,
                child_entity: None,
                child_face: None,
                kind: None,
                committed: false,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }

        if self.mate_wizard.is_none() {
            self.replace_task(host);
            let sel = host.session().view().selection();
            let saved = (sel.filter(), sel.picks().to_vec());
            let sel_mut = host.session_mut().view_mut().selection_mut();
            sel_mut.set_filter(cadio_viewer::PickFilter::Faces);
            sel_mut.hover(None);
            sel_mut.click(false);
            self.mate_wizard = Some(MateWizardState {
                id: next_mate_wizard_id(host.session()),
                parent: None,
                child: None,
                kind: cadio_model::mate::MateKind::Coincident,
                kind_chosen: false,
                saved_selection: saved,
            });
        }

        let parent_pick = if let (Some(pe), Some(pf)) = (&parsed.parent_entity, parsed.parent_face)
        {
            let anchor = crate::session::derive_topology_anchor(host.session(), pe, pf)
                .map_err(crate::session::CommandError::Refused)?;
            Some((pe.clone(), pf, anchor))
        } else {
            None
        };
        let child_pick = if let (Some(ce), Some(cf)) = (&parsed.child_entity, parsed.child_face) {
            let anchor = crate::session::derive_topology_anchor(host.session(), ce, cf)
                .map_err(crate::session::CommandError::Refused)?;
            Some((ce.clone(), cf, anchor))
        } else {
            None
        };

        let check_distinct_pe = parent_pick
            .as_ref()
            .map(|(e, _, _)| e.as_str())
            .or_else(|| {
                self.mate_wizard
                    .as_ref()
                    .and_then(|w| w.parent.as_ref().map(|(e, _, _)| e.as_str()))
            });
        if let (Some(pe), Some((ce, _, _))) = (check_distinct_pe, &child_pick)
            && pe == ce
        {
            return Err(crate::session::CommandError::Refused(format!(
                "cannot mate `{pe}` to itself: pick two distinct occurrences"
            )));
        }

        let picked = parent_pick.is_some() || child_pick.is_some();
        if let Some(wizard) = self.mate_wizard.as_mut() {
            if let Some(id) = parsed.id.filter(|s| !s.trim().is_empty()) {
                wizard.id = id;
            }
            if let Some(p) = parent_pick {
                wizard.parent = Some(p);
            }
            if let Some(c) = child_pick {
                wizard.child = Some(c);
            }
            if let Some(kind) = parsed.kind {
                wizard.kind = kind;
                wizard.kind_chosen = true;
            } else if picked && !wizard.kind_chosen {
                use cadio_model::mate::MateKind;
                wizard.kind = match (&wizard.parent, &wizard.child) {
                    (Some((pe, pf, _)), Some((ce, cf, _)))
                        if face_is_cylindrical(host.session(), pe, *pf)
                            && face_is_cylindrical(host.session(), ce, *cf) =>
                    {
                        MateKind::Concentric
                    }
                    _ => MateKind::Coincident,
                };
            }
        }

        if parsed.commit {
            let snapshot = self.mate_wizard.clone().ok_or_else(|| {
                crate::session::CommandError::Refused("no active mate wizard".to_owned())
            })?;
            let Some((pe, pf, _)) = snapshot.parent else {
                return Err(crate::session::CommandError::Refused(
                    "pick a parent face before committing mate".to_owned(),
                ));
            };
            let Some((ce, cf, _)) = snapshot.child else {
                return Err(crate::session::CommandError::Refused(
                    "pick a child face before committing mate".to_owned(),
                ));
            };
            let mate_id = snapshot.id;
            let kind = snapshot.kind;
            host.run(
                "doc.mate_from_picks",
                json!({
                    "id": mate_id,
                    "parent_entity": pe,
                    "parent_face": pf,
                    "child_entity": ce,
                    "child_face": cf,
                    "kind": kind,
                }),
            )?;
            let saved_filter = snapshot.saved_selection.0;
            self.mate_wizard = None;
            host.session_mut()
                .view_mut()
                .selection_mut()
                .set_filter(saved_filter);
            let info = crate::session::builtin::MateWizardInfo {
                active: false,
                step: 0,
                id: Some(mate_id),
                parent_entity: Some(pe),
                parent_face: Some(pf),
                child_entity: Some(ce),
                child_face: Some(cf),
                kind: Some(kind),
                committed: true,
            };
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }

        let info = self
            .mate_wizard
            .as_ref()
            .ok_or_else(|| CommandError::Refused("mate wizard not initialized".to_owned()))?
            .info();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(info).unwrap_or_else(|_| json!({ "active": true })),
            warnings: Vec::new(),
        })
    }

    pub(super) fn apply_config_draft(
        &mut self,
        host: &mut impl Host,
        params: &Value,
    ) -> Result<crate::session::CallOutcome, crate::session::CommandError> {
        let parsed: crate::session::builtin::ConfigDraftParams =
            serde_json::from_value(params.clone()).map_err(|err| {
                crate::session::CommandError::InvalidParams(format!(
                    "invalid config draft params: {err}"
                ))
            })?;
        if parsed.cancel && parsed.commit {
            return Err(crate::session::CommandError::Refused(
                "specify either `commit` or `cancel`, not both".to_owned(),
            ));
        }
        if parsed.cancel {
            self.config_draft = None;
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(crate::session::builtin::ConfigDraftInfo {
                    active: false,
                    name: String::new(),
                    committed: false,
                })
                .unwrap_or_else(|_| json!({ "active": false })),
                warnings: Vec::new(),
            });
        }
        if self.config_draft.is_none() && parsed.open != Some(false) {
            host.clear_parameter_edit();
            self.config_draft = Some(parsed.name.clone().unwrap_or_default());
        } else if let Some(name) = parsed.name {
            self.config_draft = Some(name);
        }
        if parsed.commit {
            let name = self
                .config_draft
                .as_deref()
                .unwrap_or_default()
                .trim()
                .to_owned();
            let session = host.session();
            if session.configurations().contains_key(&name) {
                return Err(CommandError::Refused(format!(
                    "configuration `{name}` already exists"
                )));
            }
            // An explicit override is an input even if its base expression is derived.
            let active = session
                .active_configuration()
                .and_then(|active| session.configurations().get(active));
            let mut snapshot = session.evaluated_parameters().clone();
            for (key, expr) in session.parameters() {
                if !active.is_some_and(|row| row.parameters.contains_key(key))
                    && !cadio_model::referenced_identifiers(expr)
                        .map_err(|error| CommandError::Refused(error.to_string()))?
                        .is_empty()
                {
                    snapshot.remove(key);
                }
            }
            host.run(
                cadio_model::commands::SET_CONFIGURATION,
                json!({
                    "name": name,
                    "parameters": snapshot,
                }),
            )?;
            self.config_draft = None;
            return Ok(crate::session::CallOutcome {
                result: serde_json::to_value(crate::session::builtin::ConfigDraftInfo {
                    active: false,
                    name,
                    committed: true,
                })
                .unwrap_or_else(|_| json!({ "committed": true })),
                warnings: Vec::new(),
            });
        }
        let active = self.config_draft.is_some();
        let name = self.config_draft.clone().unwrap_or_default();
        Ok(crate::session::CallOutcome {
            result: serde_json::to_value(crate::session::builtin::ConfigDraftInfo {
                active,
                name,
                committed: false,
            })
            .unwrap_or_else(|_| json!({ "active": active })),
            warnings: Vec::new(),
        })
    }
}
