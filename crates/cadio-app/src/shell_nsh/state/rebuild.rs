//! A background result may update only the tab and revision that submitted it.
use super::{CallOutcome, CommandError, Workbench};
use crate::session::{builtin, rebuild::RebuildScheduler};
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) struct Rebuild {
    pub(super) scheduler: RebuildScheduler,
    revision: u64,
}

impl Workbench {
    pub(in crate::shell_nsh) fn rebuild_waker(&mut self, sender: async_channel::Sender<()>) {
        self.rebuild_wake = Some(sender);
    }

    pub(super) fn rebuild_command(
        &mut self,
        id: &str,
        params: Value,
    ) -> Result<CallOutcome, CommandError> {
        let ui = self.command_snapshot();
        let tab = &mut self.tabs[self.active];
        let mut out = self
            .registry
            .call(id, params.clone(), &mut tab.session, &ui)?;
        if id == "ui.rebuild_cancel" {
            if let Some(generation) = tab.rebuild.as_mut().and_then(|r| r.scheduler.cancel()) {
                out.result = json!({"cancelled":true, "generation":generation});
            }
            return Ok(out);
        }
        let doc = builtin::prepare_rebuild_document(
            &self.registry,
            &tab.session,
            params["text"].as_str(),
        )?;
        let worker = tab.rebuild.get_or_insert_with(|| {
            let tx = self.rebuild_wake.clone();
            Rebuild {
                scheduler: RebuildScheduler::with_wake(Arc::new(move || {
                    if let Some(tx) = &tx {
                        let _ = tx.try_send(());
                    }
                })),
                revision: tab.session.revision(),
            }
        });
        worker.revision = tab.session.revision();
        let generation = worker.scheduler.submit_at(
            doc,
            out.result["delay_ms"].as_u64().unwrap_or(0),
            crate::session::program::ReplayLocation::of(&tab.session),
        );
        out.result["generation"] = json!(generation);
        Ok(out)
    }

    /// Drain ready rebuilds on the owning UI thread. Idle windows have no polling timer.
    pub fn pump_rebuilds(&mut self) -> bool {
        let mut changed = false;
        let mut dismiss = false;
        let mut completed = Vec::new();
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let Some(rebuild) = &mut tab.rebuild else {
                continue;
            };
            if rebuild.revision != tab.session.revision() && rebuild.scheduler.cancel().is_some() {
                changed = true;
            }
            let previous = rebuild.scheduler.progress().cloned();
            if let Some(result) = rebuild.scheduler.poll() {
                match result.outcome {
                    Ok(evaluated) => {
                        tab.session.apply_evaluated(evaluated);
                        tab.print_preview.sync(&mut tab.session);
                        tab.source.cancel_scrub();
                        tab.panels.source_draft = None;
                        tab.fit_pending = true;
                        completed.push(index);
                        if index == self.active {
                            dismiss = true;
                            self.status =
                                format!("Rebuilt {} features", tab.session.features().len());
                        }
                    }
                    Err(e) if index == self.active => self.status = e.to_string(),
                    Err(_) => {}
                }
                changed = true;
            }
            changed |= previous.as_ref() != rebuild.scheduler.progress();
        }
        for index in completed {
            self.save_recovery(index);
        }
        if dismiss {
            self.dismiss();
        }
        changed
    }
}
