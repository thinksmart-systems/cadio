//! Running a script of commands against a document, without a window.
//!
//! This is the same path an agent takes: a list of requests, each one answered
//! by the registry. A step that fails stops the run and is reported with its
//! index, so a caller can see exactly where the plan stopped.

use std::time::Instant;

use cadio_model::{Document, DocumentError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::agent::{AgentCore, Request as AgentRequest};

use super::driver::Request;
use super::{ProgramError, Registry, Session, UiSnapshot};

/// A script: commands in order.
#[derive(Clone, Debug, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub steps: Vec<Request>,
    /// The revision the plan was written against. A plan that names one refuses to start on a
    /// document that has moved: a person's edit is the edit that survives, and a straddling plan is
    /// not a plan anyone can reason about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub if_revision: Option<u64>,
    /// The folders this plan may write in, for the steps that name a file. A plan that writes without
    /// stating a folder is refused by the same rule a channel call is: there is no unscoped default.
    #[serde(default)]
    pub allow_paths: Vec<std::path::PathBuf>,
}

/// What happened to one step.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct StepReport {
    pub index: usize,
    pub id: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
    /// How long the step took, in milliseconds, measured once.
    pub elapsed_ms: f64,
}

/// The whole run.
#[derive(Clone, Debug, PartialEq, Serialize, schemars::JsonSchema)]
pub struct PlanReport {
    /// Whether every step ran.
    pub ok: bool,
    /// The index of the step that stopped the run, if one did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed_at: Option<usize>,
    pub steps: Vec<StepReport>,
    /// Whether the steps that ran before the failure were undone, so the plan left nothing applied.
    /// A plan that names a stale revision refuses before its first step and reports `false` here
    /// because there was nothing to undo.
    pub rolled_back: bool,
    /// The document at the end, as `observe.document` describes it.
    pub document: Value,
    /// Identity-level comparison against the baseline document, when computed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<Value>,
    /// Canonical patch against the base document, when a plan ran against one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<Value>,
}

fn snapshot(core: &AgentCore, session: &Session) -> UiSnapshot {
    UiSnapshot {
        agent: core
            .state()
            .lock()
            .map(|state| state.clone())
            .unwrap_or_default(),
        capture: Some(crate::gpu::capture),
        grid: session.view().grid(),
        display: session.view().display(),
        ..UiSnapshot::default()
    }
}

fn observe_document(session: &mut Session, registry: &Registry, core: &mut AgentCore) -> Value {
    core.answer(
        session,
        registry,
        snapshot(core, session),
        AgentRequest {
            id: "observe.document".to_owned(),
            params: json!({}),
            token: String::new(),
            if_revision: None,
            allow_paths: Vec::new(),
        },
    )
    .result
    .unwrap_or(Value::Null)
}

/// Run every step, stopping at the first failure.
pub fn run(plan: &Plan) -> PlanReport {
    let mut session = Session::new();
    let registry = Registry::new(super::builtin());
    let mut core = AgentCore::new();
    run_steps(plan, &mut session, &registry, &mut core, |_| {})
}

/// Parse and replay a standalone `.cadio` document program through `Registry` and `program::replay`.
///
/// Refuses unknown schema versions, unknown commands, refused calls, and entity identity
/// mismatches with `ok: false`, `failed_at: Some(idx)`, structured error, and `rolled_back: false`.
/// On success, returns the observed `document` and identity-level `diff` from an empty document.
pub fn run_program(source: &str) -> PlanReport {
    let registry = Registry::new(super::builtin());
    let mut core = AgentCore::new();
    let (document, mut session, steps) = match replay_document(source, &registry) {
        Ok(replayed) => replayed,
        Err(report) => return *report,
    };

    let document_json = observe_document(&mut session, &registry, &mut core);
    let mut empty = Session::new();
    empty.set_units(document.units);
    let diff = super::builtin::compare_sessions(&empty, &session, None)
        .ok()
        .and_then(|res| serde_json::to_value(res).ok());

    PlanReport {
        ok: true,
        failed_at: None,
        steps,
        rolled_back: false,
        document: document_json,
        diff,
        patch: None,
    }
}

/// Replay `base_source` into a session, run `plan` against it via [`run_steps`], and on success
/// emit both an identity-level `diff` against `base_source` and a canonical `patch` bound to
/// `base_digest`.
pub fn run_against_document(base_source: &str, plan: &Plan) -> PlanReport {
    let registry = Registry::new(super::builtin());
    let mut core = AgentCore::new();
    let (base_doc, mut session, _) = match replay_document(base_source, &registry) {
        Ok(replayed) => replayed,
        Err(report) => return *report,
    };

    let base_digest = base_doc.digest().to_string();
    session.set_recording(true);
    session.set_program(base_doc.program.clone());
    let base_snapshot = session.clone_document();
    let base_undo_depth = session.undo_depth();

    let mut report = run_steps(plan, &mut session, &registry, &mut core, |_| {});
    if !report.ok {
        return report;
    }

    let diff = match super::builtin::compare_sessions(&base_snapshot, &session, None) {
        Ok(diff) => match serde_json::to_value(diff) {
            Ok(value) => value,
            Err(error) => {
                return rollback_comparison_failure(
                    report,
                    &mut session,
                    base_undo_depth,
                    &registry,
                    &mut core,
                    "doc.compare",
                    error.to_string(),
                );
            }
        },
        Err(reason) => {
            return rollback_comparison_failure(
                report,
                &mut session,
                base_undo_depth,
                &registry,
                &mut core,
                "doc.compare",
                reason,
            );
        }
    };

    let patch = match build_patch(&base_doc, &base_digest, &base_snapshot, &session, &registry) {
        Ok(value) => value,
        Err(reason) => {
            return rollback_comparison_failure(
                report,
                &mut session,
                base_undo_depth,
                &registry,
                &mut core,
                "doc.patch",
                reason,
            );
        }
    };

    report.diff = Some(diff);
    report.patch = Some(patch);
    report
}

fn rollback_comparison_failure(
    mut report: PlanReport,
    session: &mut Session,
    base_undo_depth: usize,
    registry: &Registry,
    core: &mut AgentCore,
    id: &str,
    reason: String,
) -> PlanReport {
    let mut rolled_back = false;
    while session.undo_depth() > base_undo_depth {
        if !session.undo() {
            break;
        }
        rolled_back = true;
    }
    let idx = report.steps.len();
    report.ok = false;
    report.failed_at = Some(idx);
    report.rolled_back = rolled_back;
    report.document = observe_document(session, registry, core);
    report.steps.push(StepReport {
        index: idx,
        id: id.to_owned(),
        ok: false,
        result: None,
        error: Some(json!({
            "kind": "refused",
            "message": reason,
        })),
        elapsed_ms: 0.0,
    });
    report.diff = None;
    report.patch = None;
    report
}

/// Run a plan against a session someone else owns, sending each step with the revision the plan
/// expects.
///
/// A step is not a local call with a local check: it is an `agent::Request` carrying
/// `if_revision`, answered by `AgentCore` — the same gate the channel uses. So "the plan remembers
/// its revision" is a property of the request, not of a comparison this function makes on the side.
pub fn run_steps<F>(
    plan: &Plan,
    session: &mut Session,
    registry: &Registry,
    core: &mut AgentCore,
    mut between: F,
) -> PlanReport
where
    F: FnMut(&mut Session),
{
    let mut steps = Vec::new();
    let mut failed_at = None;
    let start = session.revision();
    if let Some(written) = plan.if_revision
        && written != start
    {
        return PlanReport {
            ok: false,
            failed_at: Some(0),
            steps: vec![StepReport {
                index: 0,
                id: "plan.if_revision".to_owned(),
                ok: false,
                result: None,
                error: Some(json!({
                    "kind": "stale_revision",
                    "message": format!(
                        "this plan was written against revision {written} and the document is at \
                         {start}; nothing was applied"
                    ),
                })),
                elapsed_ms: 0.0,
            }],
            rolled_back: false,
            document: Value::Null,
            diff: None,
            patch: None,
        };
    }
    // A plan is one transaction: the depth the undo history stands at is the document the plan
    // started from, and a step that fails puts it back there. Two things make that impossible, and
    // the report says so rather than claiming a rollback it did not perform: a step that replaces the
    // history (one that loads another document), and an edit that arrives between steps — that edit
    // is the person's, it is not the plan's to undo, and undoing past it would discard it.
    let mut started_at = session.undo_depth();
    let mut expected = start;

    for (index, step) in plan.steps.iter().enumerate() {
        let started = Instant::now();
        let response = core.answer(
            session,
            registry,
            snapshot(core, session),
            AgentRequest {
                id: step.id.clone(),
                params: step.params.clone(),
                token: String::new(),
                // Sent, not assumed: the plan states the revision it expects and the gate enforces it.
                if_revision: Some(expected),
                allow_paths: plan.allow_paths.clone(),
            },
        );
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        let ok = response.ok;
        steps.push(StepReport {
            index,
            id: step.id.clone(),
            ok,
            result: response.result,
            error: response.error,
            elapsed_ms,
        });
        if !ok {
            failed_at = Some(index);
            break;
        }
        expected = session.revision();
        let before = session.revision();
        between(session);
        if session.revision() != before {
            // Someone edited the document between two steps. Their edit becomes the floor: the plan's
            // steps below it are not undone, because a document that loses the edit under it is not
            // the document anyone agreed to.
            started_at = session.undo_depth();
        }
    }

    let mut rolled_back = false;
    if failed_at.is_some() {
        while session.undo_depth() > started_at {
            if !session.undo() {
                break;
            }
            rolled_back = true;
        }
    }

    let document = observe_document(session, registry, core);

    PlanReport {
        ok: failed_at.is_none(),
        failed_at,
        rolled_back,
        steps,
        document,
        diff: None,
        patch: None,
    }
}

fn document_error_json(error: &DocumentError) -> Value {
    let kind = match error {
        DocumentError::UnsupportedSchema { .. } => "unsupported_schema",
        _ => "invalid_document",
    };
    json!({
        "kind": kind,
        "message": error.to_string(),
    })
}

fn program_error_json(error: &ProgramError) -> Value {
    match error {
        ProgramError::UnknownCommand { record, command } => json!({
            "kind": "unknown_command",
            "record": record,
            "command": command,
            "message": error.to_string(),
        }),
        ProgramError::Refused { record, .. } => json!({
            "kind": "refused",
            "record": record,
            "message": error.to_string(),
        }),
        ProgramError::IdentityMismatch {
            record,
            expected,
            actual,
        } => json!({
            "kind": "identity_mismatch",
            "record": record,
            "expected": expected,
            "actual": actual,
            "message": error.to_string(),
        }),
    }
}

fn replay_document(
    source: &str,
    registry: &Registry,
) -> Result<(Document, Session, Vec<StepReport>), Box<PlanReport>> {
    let parse_started = Instant::now();
    let document = match Document::parse(source) {
        Ok(document) => document,
        Err(error) => {
            return Err(Box::new(PlanReport {
                ok: false,
                failed_at: Some(0),
                steps: vec![StepReport {
                    index: 0,
                    id: "document.parse".to_owned(),
                    ok: false,
                    result: None,
                    error: Some(document_error_json(&error)),
                    elapsed_ms: parse_started.elapsed().as_secs_f64() * 1000.0,
                }],
                rolled_back: false,
                document: Value::Null,
                diff: None,
                patch: None,
            }));
        }
    };

    let validate_started = Instant::now();
    if let Err(error) = super::program::validate(registry, &document) {
        let elapsed_ms = validate_started.elapsed().as_secs_f64() * 1000.0;
        let (idx, id) = match &error {
            ProgramError::UnknownCommand { record, command } => (
                document
                    .program
                    .iter()
                    .position(|candidate| candidate.id == *record)
                    .unwrap_or(0),
                command.clone(),
            ),
            _ => (0, "document.validate".to_owned()),
        };
        return Err(Box::new(PlanReport {
            ok: false,
            failed_at: Some(idx),
            steps: vec![StepReport {
                index: idx,
                id,
                ok: false,
                result: None,
                error: Some(program_error_json(&error)),
                elapsed_ms,
            }],
            rolled_back: false,
            document: Value::Null,
            diff: None,
            patch: None,
        }));
    }

    let ui = UiSnapshot::default();
    let mut session = super::program::prepare_replay_session(&document);
    let mut steps = Vec::with_capacity(document.program.len());
    for (index, record) in document.program.iter().enumerate() {
        let started = Instant::now();
        match super::program::replay_record(registry, &mut session, &ui, record) {
            Ok(()) => {
                steps.push(StepReport {
                    index,
                    id: record.command.clone(),
                    ok: true,
                    result: Some(json!({
                        "record": record.id,
                        "resolved": record.resolved,
                    })),
                    error: None,
                    elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
                });
            }
            Err(error) => {
                steps.push(StepReport {
                    index,
                    id: record.command.clone(),
                    ok: false,
                    result: None,
                    error: Some(program_error_json(&error)),
                    elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
                });
                return Err(Box::new(PlanReport {
                    ok: false,
                    failed_at: Some(index),
                    steps,
                    rolled_back: false,
                    document: Value::Null,
                    diff: None,
                    patch: None,
                }));
            }
        }
    }
    session.merge_display_faces();
    Ok((document, session, steps))
}

fn build_patch(
    base_doc: &Document,
    base_digest: &str,
    base_snapshot: &Session,
    after_session: &Session,
    registry: &Registry,
) -> Result<Value, String> {
    let mut after_doc = super::program::save(after_session);
    // Keep the base document's identity so an empty plan yields an identical digest.
    after_doc.id = base_doc.id.clone();

    let (replay_ok, drift) = match super::builtin::replay_patch_document(registry, &after_doc) {
        Ok((_, drift)) => (drift.is_empty(), drift),
        Err(other) => (false, vec![other.to_string()]),
    };
    let review = super::builtin::build_patch_review(
        base_doc,
        base_digest.to_owned(),
        base_snapshot,
        &after_doc,
        Some(after_session.computed_features()),
        drift,
    )?;
    let valid = replay_ok && review.drift.is_empty();
    let mut value = serde_json::to_value(review).map_err(|err| err.to_string())?;
    if let Some(object) = value.as_object_mut() {
        object.insert("valid".to_owned(), Value::Bool(valid));
    }
    Ok(value)
}
