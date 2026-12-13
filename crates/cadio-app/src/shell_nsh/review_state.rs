use super::*;
impl Workbench {
    pub(in crate::shell_nsh) fn control_available(&self, id: &str, params: Option<&Value>) -> bool {
        if id == "ui.isolate" && params.and_then(|p| p["id"].as_str()).is_none() {
            return false;
        }
        if matches!(id, "ui.task" | "ui.palette_run")
            && let Some(target) = params.and_then(|p| p["command"].as_str())
        {
            let overrides = if id == "ui.task" {
                params.and_then(|p| p["params"].as_object())
            } else {
                None
            };
            return self.command_available_with_params(target, overrides);
        }
        self.command_available(id)
    }
    pub(in crate::shell_nsh) fn command_available(&self, id: &str) -> bool {
        self.command_available_with_params(id, None)
    }
    fn command_available_with_params(
        &self,
        id: &str,
        overrides: Option<&serde_json::Map<String, Value>>,
    ) -> bool {
        self.registry.get(id).is_some_and(|c| {
            c.unavailable_reason_with_params(self.session(), overrides)
                .is_none()
        }) && match id {
            "sketch.undo_point" => self.sketch_draft().is_some_and(|d| d.undo_depth() > 0),
            "doc.redo" if self.sketch_open() => false,
            "edit.undo" => self.session().has_design_undo() || self.command_available("doc.undo"),
            "ui.patch_accept" => self
                .review()
                .pending
                .as_ref()
                .is_some_and(|p| !p.has_drift(self.session())),
            "ui.patch_reject" => self.review().pending.is_some(),
            _ => true,
        }
    }

    pub(super) fn dismiss_review(&mut self) -> bool {
        let r = &mut self.tabs[self.active].review;
        if r.pending.take().is_none() {
            return false;
        }
        r.generation = r.generation.wrapping_add(1);
        true
    }
    pub(super) fn review_command(
        &mut self,
        id: &str,
        params: &Value,
        policy: Option<&Policy>,
    ) -> Option<Result<CallOutcome, CommandError>> {
        if !matches!(
            id,
            "doc.patch" | "doc.compare" | "ui.toggle_diff" | "ui.patch_accept" | "ui.patch_reject"
        ) {
            return None;
        }
        Some(self.run_review(id, params, policy))
    }
    fn run_review(
        &mut self,
        id: &str,
        params: &Value,
        policy: Option<&Policy>,
    ) -> Result<CallOutcome, CommandError> {
        let ui = self.command_snapshot();
        let tab = &mut self.tabs[self.active];
        let out = self
            .registry
            .call(id, params.clone(), &mut tab.session, &ui)?;
        match id {
            "doc.patch" => {
                let review = serde_json::from_value(out.result.clone())
                    .map_err(|e| refusal(format!("invalid patch review: {e}")))?;
                let path = params["path"]
                    .as_str()
                    .ok_or_else(|| refusal("a patch path is required"))?
                    .to_owned();
                let pending = crate::review::PendingPatchReview::new(
                    &tab.session,
                    &self.registry,
                    path,
                    review,
                );
                let vp = tab.session.view().viewport();
                if vp.width >= 8. && vp.height >= 8. {
                    let mut scene = tab.session.scene();
                    pending.project(&mut scene);
                    if let Some(bounds) = crate::review::bounds(&scene) {
                        tab.session.view_mut().camera_mut().fit(bounds, vp);
                        tab.fit_pending = false;
                    }
                }
                tab.review.pending = Some(pending);
                tab.review.open = true;
                tab.review.generation = tab.review.generation.wrapping_add(1);
            }
            "doc.compare" => {
                tab.review.comparison = Some(out.result.clone());
                tab.review.comparison_generation = tab.review.comparison_generation.wrapping_add(1);
                tab.review.open = true;
            }
            "ui.toggle_diff" => {
                tab.review.open = out.result["open"].as_bool().unwrap_or(!tab.review.open)
            }
            "ui.patch_reject" => return Ok(done(json!({"rejected":self.dismiss_review()}))),
            "ui.patch_accept" => {
                let p = tab
                    .review
                    .pending
                    .as_ref()
                    .ok_or_else(|| refusal("no pending patch review"))?;
                if p.has_drift(&tab.session) {
                    return Err(refusal(p.drift_reasons(&tab.session).join("; ")));
                }
                let path = p.path.clone();

                let args = json!({
                    "path":path, "discard":true,
                    "base_digest":p.review.base_digest, "expected_digest":p.review.digest
                });
                let applied = self.dispatch("doc.apply_patch", args, policy)?;
                self.dismiss_review();
                return Ok(CallOutcome {
                    result: json!({"applied":true,"path":path,"revision":self.session().revision()}),
                    warnings: applied.warnings,
                });
            }
            _ => unreachable!(),
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_agent_accept_must_still_be_allowed_to_read_the_proposal() {
        let path =
            std::env::temp_dir().join(format!("cadio-review-agent-{}.cadio", std::process::id()));
        let mut proposal = Workbench::new();
        proposal.call("doc.create_body", json!({})).unwrap();
        std::fs::write(
            &path,
            crate::session::program::save(proposal.session()).to_text(),
        )
        .unwrap();
        let mut b = Workbench::new();
        b.call("doc.patch", json!({"path":path})).unwrap();
        let err = b
            .call_with_policy("ui.patch_accept", json!({}), Some(&Policy::new(vec![])))
            .unwrap_err();
        assert!(err.to_string().contains("allow_paths"));
        assert!(b.session().features().is_empty() && b.review().pending.is_some());
        std::fs::remove_file(path).unwrap();
    }
}
