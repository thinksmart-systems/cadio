//! Live `nsh-ui-sdk` [`LiveAgentBridge`] adapter for the mounted native workbench.
//!
//! Executing `ui.sdk_snapshot` and `ui.sdk_act` over the window agent channel
//! drops the [`RefCell<Workbench>`] borrow before invoking [`LiveAgentBridge`]
//! handlers so semantic controls (buttons, inputs, tabs) can safely borrow the
//! workbench on the UI thread while sharing the SDK's re-entrancy guard,
//! panic-safe policy stack, and section-filtered snapshots.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nsh_ui_sdk::{
    ActOptions, AgentStep, LiveAgentBridge, LiveBridgeError, LiveSnapshotOptions,
    MAX_SNAPSHOT_COMPONENTS, current_bridge_policy,
};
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

pub(super) fn active_sdk_policy() -> Option<Arc<Policy>> {
    current_bridge_policy::<Policy>()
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
    bridge: Option<&LiveAgentBridge>,
    params: SdkSnapshotParams,
) -> Result<Value, CommandError> {
    let info = match bridge {
        Some(bridge) => {
            let options = LiveSnapshotOptions {
                section: params.section,
                include_off_page: params.include_off_page.unwrap_or(true),
                // Fetch unlimited matching components so `more` counts omitted
                // items accurately after section filtering.
                limit: Some(0),
            };
            match bridge.snapshot(options) {
                Ok(mut raw) => {
                    let effective_limit = params.limit.unwrap_or(MAX_SNAPSHOT_COMPONENTS);
                    let more = if effective_limit > 0 && raw.len() > effective_limit {
                        let omitted = raw.len() - effective_limit;
                        raw.truncate(effective_limit);
                        Some(omitted)
                    } else {
                        None
                    };
                    let components = raw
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
                        more,
                    }
                }
                Err(LiveBridgeError::Detached) => SdkSnapshotInfo {
                    mounted: false,
                    components: Vec::new(),
                    more: None,
                },
                Err(err @ LiveBridgeError::Reentrant) => {
                    return Err(CommandError::Refused(err.to_string()));
                }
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
    bridge: Option<&LiveAgentBridge>,
    params: SdkActParams,
    policy: Option<&Policy>,
) -> Result<Value, CommandError> {
    let info = match bridge {
        Some(bridge) => {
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
            let options = ActOptions {
                allow: None,
                allow_decision: None,
                settle: None,
                cancel: None,
                continue_on_error: params.continue_on_error,
            };
            let outcome = match policy {
                Some(policy) => {
                    bridge.act_batch_with_policy(&steps, options, Arc::new(policy.clone()))
                }
                None => bridge.act_batch(&steps, options),
            };
            match outcome {
                Ok(batch) => {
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
                Err(LiveBridgeError::Detached) => SdkActInfo {
                    mounted: false,
                    ok: false,
                    stopped_at: Some(0),
                    appeared: Vec::new(),
                    changes: Vec::new(),
                    results: Vec::new(),
                },
                Err(err @ LiveBridgeError::Reentrant) => {
                    return Err(CommandError::Refused(err.to_string()));
                }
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
    bridge: Option<&LiveAgentBridge>,
    command: SdkCommand,
    policy: Option<&Policy>,
) -> Result<Value, CommandError> {
    match command {
        SdkCommand::Snapshot(params) => execute_sdk_snapshot(bridge, params),
        SdkCommand::Act(params) => execute_sdk_act(bridge, params, policy),
    }
}

impl Workbench {
    /// Attach the mounted window's live `nsh-ui-sdk` [`LiveAgentBridge`].
    pub(in crate::shell_nsh) fn attach_sdk_bridge(&mut self, bridge: LiveAgentBridge) {
        self.sdk_bridge = Some(bridge);
    }

    /// Detach the `nsh-ui-sdk` [`LiveAgentBridge`] when the native root unmounts.
    pub(in crate::shell_nsh) fn detach_sdk_bridge(&mut self) {
        if let Some(bridge) = self.sdk_bridge.take() {
            bridge.detach();
        }
    }

    /// Return the attached `nsh-ui-sdk` [`LiveAgentBridge`], if any.
    pub fn sdk_bridge(&self) -> Option<LiveAgentBridge> {
        self.sdk_bridge.clone()
    }

    pub(super) fn sdk_agent_command(
        &self,
        id: &str,
        params: Value,
    ) -> Result<CallOutcome, CommandError> {
        let command = parse_sdk_command(id, params)?;
        if self
            .sdk_bridge
            .as_ref()
            .is_some_and(LiveAgentBridge::is_attached)
        {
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
        use crate::shell_nsh::viewport::glint_trace;
        let trace = glint_trace::input(&request.id);
        let before = self.session().revision();
        let started = crate::time::Instant::now();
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
                AgentCore::effective_params(&request),
                Some(&Policy::new(request.allow_paths.clone())),
            ) {
                Ok(out) => Response::ok(out.result),
                Err(err) => Response::error(err.to_json_with_remediation(
                    &self.registry,
                    self.session(),
                    &request.id,
                    &request.params,
                )),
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
        if let Some(seq) = trace {
            glint_trace::applied(seq, response.ok, self.session().revision());
        }
        self.finish_task(&request, &response, parameters);
        response
    }
}

/// Answer one authenticated window-agent request, dropping the [`Workbench`] borrow
/// around live `nsh-ui-sdk` `snapshot` / `act` execution so semantic control handlers
/// can safely mutate the workbench on the UI thread.
pub fn answer_agent_with_sdk(
    ui: &Rc<RefCell<Workbench>>,
    core: &mut AgentCore,
    sdk: Option<&LiveAgentBridge>,
    request: Request,
) -> Response {
    if !matches!(request.id.as_str(), "ui.sdk_snapshot" | "ui.sdk_act") {
        return ui.borrow_mut().answer_agent(core, request);
    }

    let (before, started, origin, parameters, prepared) = {
        let mut guard = ui.borrow_mut();
        let w = &mut *guard;
        let before = w.session().revision();
        let started = crate::time::Instant::now();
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
                    Ok(command) => Ok((command, sdk.cloned().or_else(|| w.sdk_bridge()), policy)),
                    Err(err) => Err(Response::error(err.to_json())),
                }
            }
        };
        (before, started, origin, parameters, prepared)
    };

    let response = match prepared {
        Ok((command, bridge, policy)) => {
            match execute_sdk_command(bridge.as_ref(), command, Some(&policy)) {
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use nsh_core::element::{Runtime, create_root};
    use nsh_ui_sdk::{
        AgentScope, ButtonPartsConfig, LiveAgentBridge, MAX_SNAPSHOT_COMPONENTS, use_button_parts,
        use_live_agent_bridge, with_agent_scope,
    };

    use super::{active_sdk_policy, execute_sdk_act, execute_sdk_snapshot};
    use crate::agent::Policy;
    use crate::session::{
        CommandError,
        builtin::{SdkActParams, SdkActStepParams, SdkSnapshotParams},
    };

    #[test]
    fn live_bridge_section_snapshot_survives_more_than_100_controls_and_reports_more() {
        let rt = Runtime::default();
        let _guard = rt.enter();
        let mut bridge_out: Option<LiveAgentBridge> = None;

        let root = create_root(|| {
            let bridge = use_live_agent_bridge();
            with_agent_scope(AgentScope::section("Bulk"), || {
                for idx in 0..(MAX_SNAPSHOT_COMPONENTS + 10) {
                    let _ = use_button_parts(ButtonPartsConfig::new(
                        format!("bulk:{idx}"),
                        format!("Bulk {idx}"),
                        || Ok(()),
                    ));
                }
            });
            with_agent_scope(AgentScope::section("Inspector"), || {
                let _ = use_button_parts(ButtonPartsConfig::new("insp:a", "Alpha", || Ok(())));
                let _ = use_button_parts(ButtonPartsConfig::new("insp:b", "Beta", || Ok(())));
                let _ = use_button_parts(ButtonPartsConfig::new("insp:c", "Gamma", || Ok(())));
            });
            bridge_out = Some(bridge);
        });

        let bridge = bridge_out.expect("bridge initialized");
        let full = execute_sdk_snapshot(
            Some(&bridge),
            SdkSnapshotParams {
                section: Some("Inspector".into()),
                include_off_page: Some(true),
                limit: None,
            },
        )
        .expect("section snapshot succeeds");
        assert_eq!(full["mounted"], serde_json::json!(true));
        assert_eq!(full["components"].as_array().expect("components").len(), 3);
        assert!(full.get("more").is_none());

        let paged = execute_sdk_snapshot(
            Some(&bridge),
            SdkSnapshotParams {
                section: Some("Inspector".into()),
                include_off_page: Some(true),
                limit: Some(2),
            },
        )
        .expect("paged section snapshot succeeds");
        assert_eq!(paged["components"].as_array().expect("components").len(), 2);
        assert_eq!(paged["more"], serde_json::json!(1));

        root.0.dispose();
        let detached = execute_sdk_snapshot(Some(&bridge), SdkSnapshotParams::default())
            .expect("detached snapshot returns mounted=false");
        assert_eq!(detached["mounted"], serde_json::json!(false));
        assert!(
            detached["components"]
                .as_array()
                .expect("components")
                .is_empty()
        );
    }

    #[test]
    fn live_bridge_act_propagates_policy_and_refuses_reentrancy() {
        let rt = Runtime::default();
        let _guard = rt.enter();
        let observed_allowed = Arc::new(Mutex::new(None::<Vec<PathBuf>>));
        let reentrant_err = Arc::new(Mutex::new(None::<String>));
        let mut bridge_out: Option<LiveAgentBridge> = None;

        let _root = create_root(|| {
            let bridge = use_live_agent_bridge();
            let bridge_for_btn = bridge.clone();
            let observed = Arc::clone(&observed_allowed);
            let reentrant = Arc::clone(&reentrant_err);
            let _ = use_button_parts(ButtonPartsConfig::new(
                "cadio:test_save",
                "Save",
                move || {
                    *observed.lock().expect("lock") =
                        active_sdk_policy().map(|policy| policy.allowed.clone());
                    let err =
                        execute_sdk_snapshot(Some(&bridge_for_btn), SdkSnapshotParams::default())
                            .err()
                            .map(|e| match e {
                                CommandError::Refused(msg) => msg,
                                other => format!("unexpected: {other:?}"),
                            });
                    *reentrant.lock().expect("lock") = err;
                    Ok(())
                },
            ));
            bridge_out = Some(bridge);
        });

        let bridge = bridge_out.expect("bridge initialized");
        let allowed_dir = std::env::temp_dir();
        let policy = Policy::new(vec![allowed_dir]);
        let expected_allowed = policy.allowed.clone();

        let result = execute_sdk_act(
            Some(&bridge),
            SdkActParams {
                steps: vec![SdkActStepParams {
                    target: "cadio:test_save".into(),
                    row: None,
                    action: "press".into(),
                    args: Vec::new(),
                    confirm_token: None,
                    approval_id: None,
                }],
                continue_on_error: false,
            },
            Some(&policy),
        )
        .expect("act succeeds");

        assert_eq!(result["mounted"], serde_json::json!(true));
        assert_eq!(result["ok"], serde_json::json!(true));
        assert_eq!(
            *observed_allowed.lock().expect("lock"),
            Some(expected_allowed)
        );
        let err_msg = reentrant_err
            .lock()
            .expect("lock")
            .clone()
            .expect("re-entrant call must be refused");
        assert!(
            err_msg.contains("re-entrant"),
            "unexpected refusal message: {err_msg}"
        );
        assert!(
            active_sdk_policy().is_none(),
            "policy stack must be popped after execute_sdk_act returns"
        );
    }

    #[test]
    fn live_bridge_act_reports_state_changes_and_appeared_controls() {
        use nsh_core::prelude::signal;
        use nsh_ui_sdk::{InputPartsConfig, use_input_parts};

        let rt = nsh_core::element::Runtime::default();
        let _guard = rt.enter();
        let mut bridge_out: Option<LiveAgentBridge> = None;
        let value = signal("initial".to_string());

        let _root = create_root(|| {
            let bridge = use_live_agent_bridge();
            let _ = use_input_parts(InputPartsConfig::new(
                "cadio:search_input",
                "Search",
                move || value.get(),
                move |next| {
                    value.set(next.to_string());
                    Ok(())
                },
            ));
            bridge_out = Some(bridge);
        });

        let bridge = bridge_out.expect("bridge initialized");
        let result = execute_sdk_act(
            Some(&bridge),
            SdkActParams {
                steps: vec![SdkActStepParams {
                    target: "cadio:search_input".into(),
                    row: None,
                    action: "setValue".into(),
                    args: vec![super::AnyJson(serde_json::json!("housing"))],
                    confirm_token: None,
                    approval_id: None,
                }],
                continue_on_error: false,
            },
            None,
        )
        .expect("act succeeds");

        assert_eq!(result["ok"], serde_json::json!(true));
        let changes = result["changes"].as_array().expect("changes array");
        assert!(
            changes.iter().any(|c| {
                c["key"] == "value" && c["previous"] == "initial" && c["value"] == "housing"
            }),
            "expected value change in {changes:?}"
        );
    }

    #[test]
    fn live_bridge_act_emits_presence_events_for_cadio_actor_without_stealing_focus() {
        use nsh_ui_sdk::{
            AgentPresenceStore, is_agent_action_in_progress, should_activate_window,
            use_agent_presence,
        };

        let rt = Runtime::default();
        let _guard = rt.enter();
        let mut bridge_out: Option<LiveAgentBridge> = None;
        let mut presence_out: Option<AgentPresenceStore> = None;
        let suppressed_during_press = Arc::new(Mutex::new(None::<bool>));

        let root = create_root(|| {
            let bridge = use_live_agent_bridge().with_actor(crate::shell_nsh::cadio_agent_actor());
            let presence = use_agent_presence();
            let flag = Arc::clone(&suppressed_during_press);
            let _ = use_button_parts(ButtonPartsConfig::new(
                "cadio.test_presence_btn",
                "Run Check",
                move || {
                    let suppressed =
                        is_agent_action_in_progress() && !should_activate_window(true, true, false);
                    *flag.lock().expect("lock") = Some(suppressed);
                    Ok(())
                },
            ));
            bridge_out = Some(bridge);
            presence_out = Some(presence);
        });

        let bridge = bridge_out.expect("bridge initialized");
        let presence = presence_out.expect("presence initialized");
        assert!(presence.active_cursors().is_empty());

        let result = execute_sdk_act(
            Some(&bridge),
            SdkActParams {
                steps: vec![SdkActStepParams {
                    target: "cadio.test_presence_btn".into(),
                    row: None,
                    action: "press".into(),
                    args: Vec::new(),
                    confirm_token: None,
                    approval_id: None,
                }],
                continue_on_error: false,
            },
            None,
        )
        .expect("act succeeds");

        assert_eq!(result["ok"], serde_json::json!(true));
        assert_eq!(
            *suppressed_during_press.lock().expect("lock"),
            Some(true),
            "window activation must stay suppressed while agent action executes"
        );
        assert!(
            !is_agent_action_in_progress(),
            "agent action guard must be cleared after act returns"
        );

        let cursor = presence
            .cursor_for("cadio-agent")
            .expect("cadio-agent cursor emitted");
        assert_eq!(cursor.actor.name, "Agent");
        assert_eq!(cursor.action, "press");
        assert_eq!(cursor.label.as_deref(), Some("Run Check"));
        assert!(cursor.active);

        // Read-only agent/system inspection queries must preserve the widget cursor.
        let registry = crate::session::Registry::new(crate::session::builtin::builtin());
        for query in [
            "agent.status",
            "agent.journal",
            "system.commands",
            "ui.sdk_snapshot",
        ] {
            crate::shell_nsh::agent::report_domain_presence(&presence, &registry, query, true);
        }
        let preserved = presence
            .cursor_for("cadio-agent")
            .expect("widget cursor preserved after read-only queries");
        assert_eq!(preserved.action, "press");
        assert_eq!(preserved.label.as_deref(), Some("Run Check"));
        assert_eq!(preserved.target_ref, cursor.target_ref);

        root.0.dispose();
        assert!(
            presence.cursors().is_empty(),
            "disposing root must clear agent presence state"
        );
    }
}
