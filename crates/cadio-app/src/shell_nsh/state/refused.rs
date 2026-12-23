use super::*;
use builtin::RefusalRecoverAction;

impl Workbench {
    pub(in crate::shell_nsh) fn refusal_card(&self) -> Option<&crate::refusal::RefusalCard> {
        self.tabs[self.active].refusal.as_ref()
    }

    pub(in crate::shell_nsh) fn dismiss_refusal(&mut self) {
        self.tabs[self.active].refusal = None;
    }

    pub(super) fn record_refusal(&mut self, command: &str, params: &Value, reason: &str) {
        self.tabs[self.active].refusal = Some(crate::refusal::RefusalCard::from_command(
            &self.registry,
            self.session(),
            command,
            params,
            reason,
        ));
    }

    pub(super) fn recover_refusal(
        &mut self,
        params: Value,
        policy: Option<&Policy>,
    ) -> Result<CallOutcome, CommandError> {
        let action = parsed::<builtin::RefusalRecoverParams>(params)?.action;
        let card = self
            .refusal_card()
            .cloned()
            .ok_or_else(|| refusal("no active refusal to recover — run a command first"))?;
        match action {
            RefusalRecoverAction::Locate => {
                let id = card
                    .locate_target(self.session())
                    .ok_or_else(|| {
                        refusal("no visible entity is referenced by this refusal — unhide or select the target body")
                    })?;
                self.dispatch("select.entity", json!({"entity":id}), policy)?;
                self.dispatch("view.zoom_feature", json!({"id":id}), policy)?;
                Ok(done(json!({"action":"locate","applied":true})))
            }
            RefusalRecoverAction::Reduce50 => {
                if !card.can_reduce_50() {
                    return Err(refusal(
                        "halving the parameter would fall below its valid minimum — open Edit parameters to adjust manually",
                    ));
                }
                let Some((key, value, _)) = card.numeric_param.as_ref() else {
                    return Err(refusal(
                        "no numeric parameter is available on this refusal — open Edit parameters to adjust manually",
                    ));
                };
                let mut next = card.params;
                next[key] = json!(value * 0.5);
                let applied = self.call_with_policy(&card.command, next, policy).is_ok();
                Ok(done(json!({"action":"reduce_50","applied":applied})))
            }
        }
    }
}
