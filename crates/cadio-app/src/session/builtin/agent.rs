use super::*;

/// Whether the agent journal is open.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentPanelInfo {
    pub open: bool,
}

/// The channel's record, as a command result.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentJournal {
    pub entries: Vec<crate::agent::Entry>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchAcceptInfo {
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub revision: u64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchRejectInfo {
    pub rejected: bool,
}

/// Filter categories for the interactive `agent_pane` journal timeline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentFilterName {
    #[default]
    All,
    Mutations,
    Refused,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentFilterParams {
    /// Filter category: `all`, `mutations`, or `refused`.
    pub filter: AgentFilterName,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentFilterInfo {
    pub filter: AgentFilterName,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentLocateParams {
    /// Entity/feature ID to select and frame in the viewport.
    pub target: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentLocateInfo {
    pub target: String,
    pub selected: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentUndoParams {
    /// 1-based monotonic journal sequence number of the agent mutation to undo.
    #[schemars(range(min = 1))]
    pub sequence: u64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentUndoInfo {
    pub sequence: u64,
    pub command: String,
    pub undone: bool,
    pub revision: u64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DismissRefusalInfo {
    pub dismissed: bool,
}

/// Supported recovery actions on a structured P5 refusal fallback card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RefusalRecoverAction {
    #[serde(rename = "reduce_50")]
    Reduce50,
    Locate,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefusalRecoverParams {
    /// Recovery action to invoke on the active refusal card (`reduce_50` or `locate`).
    pub action: RefusalRecoverAction,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RefusalRecoverInfo {
    pub action: RefusalRecoverAction,
    pub applied: bool,
}

pub(super) fn feedback(commands: &mut Vec<Command>) {
    commands.extend([
        command::<NoParams, PatchAcceptInfo>(
            "ui.patch_accept",
            "Accept the pending patch review in one undoable step",
            "Accept patch",
            Group::System,
            None,
            |ctx, _| {
                Ok(PatchAcceptInfo {
                    applied: false,
                    path: None,
                    revision: ctx.session.revision(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, PatchRejectInfo>(
            "ui.patch_reject",
            "Reject the pending patch review without mutating the document",
            "Reject patch",
            Group::System,
            None,
            |_, _| Ok(PatchRejectInfo { rejected: false }),
        )
        .off_tile(),
        command::<AgentFilterParams, AgentFilterInfo>(
            "ui.agent_filter",
            "Filter agent journal timeline rows (`all`, `mutations`, or `refused`)",
            "Filter journal",
            Group::System,
            None,
            |_, params| {
                Ok(AgentFilterInfo {
                    filter: params.filter,
                })
            },
        )
        .off_tile(),
        command::<AgentLocateParams, AgentLocateInfo>(
            "ui.agent_locate",
            "Select and frame an agent journal entry's target body in the viewport",
            "Locate target",
            Group::System,
            None,
            |ctx, params| {
                if params.target.trim().is_empty() {
                    return Err(CommandError::InvalidParams(
                        "`target` must name a non-empty entity id".to_owned(),
                    ));
                }
                ctx.registry.call(
                    "view.zoom_feature",
                    json!({ "id": params.target }),
                    &mut *ctx.session,
                    ctx.ui,
                )?;
                ctx.registry.call(
                    "select.entity",
                    json!({ "entity": params.target, "additive": false }),
                    &mut *ctx.session,
                    ctx.ui,
                )?;
                Ok(AgentLocateInfo {
                    target: params.target,
                    selected: true,
                })
            },
        )
        .off_tile(),
        command::<AgentUndoParams, AgentUndoInfo>(
            "ui.agent_undo",
            "Undo the latest reversible, un-superseded agent mutation",
            "Undo agent",
            Group::System,
            None,
            |ctx, params| {
                if params.sequence == 0 {
                    return Err(CommandError::InvalidParams(
                        "`sequence` must be >= 1".to_owned(),
                    ));
                }
                let entry = ctx
                    .ui
                    .agent
                    .journal
                    .iter()
                    .find(|entry| entry.sequence == params.sequence)
                    .ok_or_else(|| {
                        CommandError::Refused(format!(
                            "no agent journal entry with sequence {}",
                            params.sequence
                        ))
                    })?;
                if !entry.ok {
                    return Err(CommandError::Refused(format!(
                        "cannot undo refused agent call `{}` (#{})",
                        entry.command, entry.sequence
                    )));
                }
                if !entry.mutated {
                    return Err(CommandError::Refused(format!(
                        "cannot undo non-mutating agent call `{}` (#{})",
                        entry.command, entry.sequence
                    )));
                }
                if entry.revision_after != ctx.session.revision() {
                    return Err(CommandError::Refused(format!(
                        "cannot undo agent call `{}` from rev {} at current rev {}: only the \
                         latest un-superseded mutation can be undone without corrupting history",
                        entry.command,
                        entry.revision_after,
                        ctx.session.revision()
                    )));
                }
                if ctx.session.undo_depth() == 0 {
                    return Err(CommandError::Refused(format!(
                        "cannot undo agent call `{}`: nothing to undo",
                        entry.command
                    )));
                }
                let command = entry.command.clone();
                ctx.registry
                    .call("doc.undo", json!({}), &mut *ctx.session, ctx.ui)?;
                Ok(AgentUndoInfo {
                    sequence: params.sequence,
                    command,
                    undone: true,
                    revision: ctx.session.revision(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, DismissRefusalInfo>(
            "ui.dismiss_refusal",
            "Dismiss the active structured P5 refusal card without mutating the document",
            "Dismiss refusal",
            Group::System,
            None,
            |_, _| Ok(DismissRefusalInfo { dismissed: false }),
        )
        .off_tile(),
        command::<RefusalRecoverParams, RefusalRecoverInfo>(
            "ui.refusal_recover",
            "Invoke a structured P5 refusal card recovery action (`reduce_50` or `locate`)",
            "Recover refusal",
            Group::System,
            None,
            |_, params| {
                Ok(RefusalRecoverInfo {
                    action: params.action,
                    applied: false,
                })
            },
        )
        .off_tile(),
    ]);
}

pub(super) fn channel(commands: &mut Vec<Command>) {
    commands.extend([
        // The operator's three verbs over the channel: stop what has not started, open it, close it.
        // Each states a wish; the window is the only thing that can listen, and it acts on the wish
        // before the next frame, so a headless session asked to listen simply reports that it is not.
        command::<NoParams, crate::agent::AgentState>(
            "agent.stop",
            "Stop the agent channel before its next command, applying nothing",
            "Stop agent",
            Group::System,
            None,
            |ctx, _| {
                ctx.session.request_stop();
                Ok(ctx.ui.agent.clone())
            },
        )
        .off_tile(),
        command::<NoParams, crate::agent::AgentState>(
            "agent.listen",
            "Open the agent channel on this window",
            "Listen for agents",
            Group::System,
            None,
            |ctx, _| {
                ctx.session.request_agent(true);
                Ok(ctx.ui.agent.clone())
            },
        )
        .off_tile(),
        command::<NoParams, crate::agent::AgentState>(
            "agent.close",
            "Close the agent channel and remove its socket",
            "Close the channel",
            Group::System,
            None,
            |ctx, _| {
                ctx.session.request_agent(false);
                Ok(ctx.ui.agent.clone())
            },
        )
        .off_tile(),
        // What the channel is doing, and what it has carried. Read-only, and the same record the
        // window's own status line shows, so an agent and a person cannot be told different things.
        command::<NoParams, crate::agent::AgentState>(
            "agent.status",
            "What the agent channel is doing",
            "Agent status",
            Group::System,
            None,
            |ctx, _| Ok(ctx.ui.agent.clone()),
        )
        .off_tile(),
        // A script of commands, each one sent with the revision the plan expects. This is the
        // multi-step path: a client that must not straddle someone's edit sends one of these instead
        // of a sequence of calls, and every step goes through the same gate as a single request.
        command::<crate::session::plan::Plan, crate::session::plan::PlanReport>(
            "plan.run",
            "Run a script of commands, each pinned to the revision it expects",
            "Run a plan",
            Group::System,
            None,
            |ctx, plan| {
                let registry = crate::session::Registry::new(crate::session::builtin());
                let mut core = crate::agent::AgentCore::new();
                Ok(crate::session::plan::run_steps(
                    &plan,
                    ctx.session,
                    &registry,
                    &mut core,
                    |_| {},
                ))
            },
        )
        .off_tile(),
        command::<NoParams, AgentJournal>(
            "agent.journal",
            "The calls the channel has carried, newest first",
            "Agent journal",
            Group::System,
            None,
            |ctx, _| {
                Ok(AgentJournal {
                    entries: ctx.ui.agent.journal.clone(),
                })
            },
        )
        .off_tile(),
    ]);
}
