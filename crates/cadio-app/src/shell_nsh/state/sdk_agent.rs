//! Live `nsh-ui-sdk` [`AgentRegistry`] bridge for the mounted native workbench.
//!
//! Executing `ui.sdk_snapshot` and `ui.sdk_act` over the window agent channel
//! drops the [`RefCell<Workbench>`] borrow before invoking `AgentRegistry`
//! handlers so semantic controls (buttons, inputs, tabs) can safely borrow the
//! workbench on the UI thread without re-entrancy panics.

use std::cell::RefCell;
use std::rc::Rc;

use nsh_ui_agent::{ActOptions, AgentRegistry, AgentSnapshotOptions, AgentStep};
use serde_json::Value;

use super::{Workbench, done, parsed, restore};
use crate::agent::{AgentCore, Decision, Policy, Request, Response};
use crate::session::{
    CallOutcome, CommandError,
    builtin::{
        AnyJson, SdkActInfo, SdkActParams, SdkSnapshotInfo, SdkSnapshotParams,
        validate_sdk_act_params,
    },
};

thread_local! {
    static ACTIVE_SDK_POLICY: RefCell<Option<Policy>> = const { RefCell::new(None) };
}

pub(super) fn active_sdk_policy() -> Option<Policy> {
    ACTIVE_SDK_POLICY.with(|slot| slot.borrow().clone())
}

struct SdkPolicyGuard {
    previous: Option<Policy>,
}

impl SdkPolicyGuard {
    fn enter(policy: Option<&Policy>) -> Self {
        let previous = ACTIVE_SDK_POLICY.with(|slot| slot.replace(policy.cloned()));
        Self { previous }
    }
}

impl Drop for SdkPolicyGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        ACTIVE_SDK_POLICY.with(|slot| {
            *slot.borrow_mut() = previous;
        });
    }
}

enum SdkCommand {
    Snapshot(SdkSnapshotParams),
    Act(SdkActParams),
}

fn parse_sdk_command(id: &str, params: Value) -> Result<SdkCommand, CommandError> {
    match id {
        "ui.sdk_snapshot" => Ok(SdkCommand::Snapshot(parsed(params)?)),
        "ui.sdk_act" => {
            let act: SdkActParams = parsed(params)?;
            validate_sdk_act_params(&act)?;
            Ok(SdkCommand::Act(act))
        }
        other => Err(CommandError::UnknownCommand(other.to_owned())),
    }
}

fn execute_sdk_snapshot(
    registry: Option<&AgentRegistry>,
    params: SdkSnapshotParams,
) -> Result<Value, CommandError> {
    let info = match registry {
        Some(registry) => {
            let page = registry.snapshot_page(&AgentSnapshotOptions {
                section: params.section,
                include_off_page: params.include_off_page,
                limit: params.limit,
            });
            let components = page
                .components
                .into_iter()
                .map(|component| {
                    serde_json::to_value(component)
                        .map(AnyJson)
                        .map_err(|err| CommandError::Refused(err.to_string()))
                })
                .collect::<Result<Vec<_>, _>>()?;
            SdkSnapshotInfo {
                mounted: true,
                components,
                more: page.more,
            }
        }
        None => SdkSnapshotInfo {
            mounted: false,
            components: Vec::new(),
            more: None,
        },
    };
    serde_json::to_value(info).map_err(|err| CommandError::Refused(err.to_string()))
}

fn execute_sdk_act(
    registry: Option<&AgentRegistry>,
    params: SdkActParams,
    policy: Option<&Policy>,
) -> Result<Value, CommandError> {
    let info = match registry {
        Some(registry) => {
            let steps: Vec<AgentStep> = params
                .steps
                .into_iter()
                .map(|step| AgentStep {
                    r#ref: step.target,
                    row: step.row,
                    action: step.action,
                    args: step.args.into_iter().map(|arg| arg.0).collect(),
                    confirm_token: step.confirm_token,
                    approval_id: step.approval_id,
                })
                .collect();
            let _policy_guard = SdkPolicyGuard::enter(policy);
            let batch = registry.act_batch(
                &steps,
                ActOptions {
                    allow: None,
                    allow_decision: None,
                    settle: None,
                    cancel: None,
                    continue_on_error: params.continue_on_error,
                },
            );
            let changes = batch
                .changes
                .into_iter()
                .map(|change| {
                    serde_json::to_value(change)
                        .map(AnyJson)
                        .map_err(|err| CommandError::Refused(err.to_string()))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let results = batch
                .results
                .into_iter()
                .map(|result| {
                    serde_json::to_value(result)
                        .map(AnyJson)
                        .map_err(|err| CommandError::Refused(err.to_string()))
                })
                .collect::<Result<Vec<_>, _>>()?;
            SdkActInfo {
                mounted: true,
                ok: batch.ok,
                stopped_at: batch.stopped_at,
                appeared: batch.appeared,
                changes,
                results,
            }
        }
        None => SdkActInfo {
            mounted: false,
            ok: false,
            stopped_at: Some(0),
            appeared: Vec::new(),
            changes: Vec::new(),
            results: Vec::new(),
        },
    };
    serde_json::to_value(info).map_err(|err| CommandError::Refused(err.to_string()))
}

fn execute_sdk_command(
    registry: Option<&AgentRegistry>,
    command: SdkCommand,
    policy: Option<&Policy>,
) -> Result<Value, CommandError> {
    match command {
        SdkCommand::Snapshot(params) => execute_sdk_snapshot(registry, params),
        SdkCommand::Act(params) => execute_sdk_act(registry, params, policy),
    }
}

impl Workbench {
    /// Attach the mounted window's live `nsh-ui-sdk` [`AgentRegistry`].
    pub(in crate::shell_nsh) fn attach_sdk_registry(&mut self, registry: AgentRegistry) {
        self.sdk_registry = Some(registry);
    }

    /// Detach the `nsh-ui-sdk` [`AgentRegistry`] when the native root unmounts.
    pub(in crate::shell_nsh) fn detach_sdk_registry(&mut self) {
        self.sdk_registry = None;
    }

    /// Return the attached `nsh-ui-sdk` [`AgentRegistry`], if any.
    pub(in crate::shell_nsh) fn sdk_registry(&self) -> Option<AgentRegistry> {
        self.sdk_registry.clone()
    }

    pub(super) fn sdk_agent_command(
        &self,
        id: &str,
        params: Value,
    ) -> Result<CallOutcome, CommandError> {
        let command = parse_sdk_command(id, params)?;
        if self.sdk_registry.is_some() {
            return Err(CommandError::Refused(format!(
                "{id} requires the borrow-safe window agent channel and cannot run while the workbench is already borrowed"
            )));
        }
        execute_sdk_command(None, command, None).map(done)
    }

    pub(in crate::shell_nsh) fn answer_agent(
        &mut self,
        core: &mut AgentCore,
        request: Request,
    ) -> Response {
        let before = self.session().revision();
        let started = std::time::Instant::now();
        let origin = (
            self.active_tab_id(),
            self.tabs[self.active].document_generation,
        );
        let parameters = restore::Restore::capture(&request, self.session());
        let decision = core.begin(
            &mut self.tabs[self.active].session,
            &self.registry,
            &request,
        );
        self.agent = core.state().lock().map(|s| s.clone()).unwrap_or_default();
        let response = match decision {
            Decision::Refuse(r) => {
                let reason = r
                    .error
                    .as_ref()
                    .and_then(|e| e["message"].as_str())
                    .unwrap_or("refused");
                self.record_refusal(&request.id, &request.params, reason);
                self.status = format!("{}: {reason}", request.id);
                r
            }
            Decision::Apply => match self.call_with_policy(
                &request.id,
                request.params.clone(),
                Some(&Policy::new(request.allow_paths.clone())),
            ) {
                Ok(out) => Response::ok(out.result),
                Err(err) => Response::error(err.to_json()),
            },
        };
        let response = core.finish(self.session(), &request, before, started, response);
        self.agent = core.state().lock().map(|s| s.clone()).unwrap_or_default();
        if let Some(entry) = self.agent.journal.first() {
            self.journal_tabs.insert(entry.sequence, origin);
        }
        if let Some(last) = self.agent.journal.last() {
            self.journal_tabs.retain(|seq, _| *seq >= last.sequence);
        }
        self.finish_task(&request, &response, parameters);
        response
    }
}

/// Answer one authenticated window-agent request, dropping the [`Workbench`] borrow
/// around live `nsh-ui-sdk` `snapshot` / `act` execution so semantic control handlers
/// can safely mutate the workbench on the UI thread.
pub(in crate::shell_nsh) fn answer_agent_with_sdk(
    ui: &Rc<RefCell<Workbench>>,
    core: &mut AgentCore,
    sdk: Option<&AgentRegistry>,
    request: Request,
) -> Response {
    if !matches!(request.id.as_str(), "ui.sdk_snapshot" | "ui.sdk_act") {
        return ui.borrow_mut().answer_agent(core, request);
    }

    let (before, started, origin, parameters, prepared) = {
        let mut guard = ui.borrow_mut();
        let w = &mut *guard;
        let before = w.session().revision();
        let started = std::time::Instant::now();
        let active = w.active;
        let origin = (w.active_tab_id(), w.tabs[active].document_generation);
        let parameters = restore::Restore::capture(&request, w.session());
        let decision = core.begin(&mut w.tabs[active].session, &w.registry, &request);
        w.agent = core.state().lock().map(|s| s.clone()).unwrap_or_default();

        let prepared = match decision {
            Decision::Refuse(refused) => {
                let reason = refused
                    .error
                    .as_ref()
                    .and_then(|e| e["message"].as_str())
                    .unwrap_or("refused");
                w.record_refusal(&request.id, &request.params, reason);
                w.status = format!("{}: {reason}", request.id);
                Err(refused)
            }
            Decision::Apply => {
                let policy = Policy::new(request.allow_paths.clone());
                let checked = w
                    .registry
                    .get(&request.id)
                    .ok_or_else(|| CommandError::UnknownCommand(request.id.clone()))
                    .and_then(|command| {
                        policy
                            .check_command(
                                &command.params_schema(),
                                &request.params,
                                &request.id,
                                w.session(),
                            )
                            .map_err(CommandError::Refused)
                    })
                    .and_then(|()| parse_sdk_command(&request.id, request.params.clone()));
                match checked {
                    Ok(command) => Ok((command, sdk.cloned().or_else(|| w.sdk_registry()), policy)),
                    Err(err) => Err(Response::error(err.to_json())),
                }
            }
        };
        (before, started, origin, parameters, prepared)
    };

    let response = match prepared {
        Ok((command, registry, policy)) => {
            match execute_sdk_command(registry.as_ref(), command, Some(&policy)) {
                Ok(result) => Response::ok(result),
                Err(err) => Response::error(err.to_json()),
            }
        }
        Err(response) => response,
    };

    let mut guard = ui.borrow_mut();
    let w = &mut *guard;
    if request.id == "ui.sdk_act" && !response.ok {
        let reason = response
            .error
            .as_ref()
            .and_then(|e| e["message"].as_str())
            .unwrap_or("refused");
        w.status = format!("{}: {reason}", request.id);
    } else if request.id == "ui.sdk_act" && response.ok {
        w.status = request.id.clone();
    }
    let response = core.finish(w.session(), &request, before, started, response);
    w.agent = core.state().lock().map(|s| s.clone()).unwrap_or_default();
    if let Some(seq) = w.agent.journal.first().map(|entry| entry.sequence) {
        w.journal_tabs.insert(seq, origin);
    }
    if let Some(min_seq) = w.agent.journal.last().map(|entry| entry.sequence) {
        w.journal_tabs.retain(|seq, _| *seq >= min_seq);
    }
    w.finish_task(&request, &response, parameters);
    response
}
