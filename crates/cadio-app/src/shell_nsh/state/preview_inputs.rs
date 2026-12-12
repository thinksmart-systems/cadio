//! Text still being edited belongs to the active preview, never to the recipe.
use super::*;
use crate::typed_tasks::FieldDraft;

fn number(text: &str, send: impl FnOnce(f64) -> Result<CallOutcome, CommandError>) -> FieldDraft {
    let error = match text.trim().parse::<f64>() {
        Ok(value) if value.is_finite() => send(value).err().map(|e| e.to_string()),
        _ => Some("enter a finite number".into()),
    };
    FieldDraft {
        text: text.to_owned(),
        error,
    }
}

impl Workbench {
    pub(in crate::shell_nsh) fn pending_input(&self, key: &str) -> Option<&str> {
        self.tabs[self.active]
            .pending_inputs
            .get(key)
            .map(|d| d.text.as_str())
    }

    pub(in crate::shell_nsh) fn edit_pending_input(&mut self, key: &str, text: &str) {
        if self.session().pending().is_none() || self.task_owns_pending() {
            return;
        }
        let draft = number(text, |v| {
            self.call("doc.set_pending_param", json!({"key":key, "value":v}))
        });
        self.tabs[self.active]
            .pending_inputs
            .insert(key.to_owned(), draft);
    }

    pub(in crate::shell_nsh) fn edit_joint_input(&mut self, text: &str) {
        let Some((id, _)) = self.mate_preview.clone() else {
            return;
        };
        let draft = number(text, |v| {
            self.call("ui.mate_preview", json!({"id":id, "value":v}))
        });
        if draft.error.is_some() {
            self.clear_task_scene();
        }
        self.mate_input = Some(draft);
    }

    pub(super) fn verify_preview_input(
        &self,
        id: &str,
        params: &Value,
    ) -> Result<(), CommandError> {
        if id == "doc.commit_body" && !self.task_owns_pending() {
            for (key, draft) in &self.tabs[self.active].pending_inputs {
                if let Some(error) = &draft.error {
                    return Err(refusal(format!("{key}: {error}")));
                }
            }
        }
        if id == "ui.mate_preview"
            && params["commit"] == true
            && let Some((joint, _)) = &self.mate_preview
            && params["id"] == joint.as_str()
            && let Some(error) = self
                .mate_input
                .as_ref()
                .and_then(|draft| draft.error.as_deref())
        {
            return Err(refusal(error));
        }
        Ok(())
    }
}
