//! Compact progressive-disclosure MCP facade for Cadio, built on
//! `nsh-ui-agent::catalog` and `nsh-agent-mcp::CatalogMcpServer`.
//!
//! Exposes `cmd_catalog`, `cmd_exec`, `cadio_eval`, and `cadio_inspect` backed
//! 100% by Cadio's authoritative command registry (`session::Registry`) while
//! preserving `allow_paths`, `if_revision` locking, transactional rollback,
//! delta-first body observation, and `sync:` artifact staleness tracking.

use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};

#[cfg(not(unix))]
use crate::mcp_catalog_fallback::{
    CatalogMcpServer, CatalogServerConfig, CatalogToolMode, CustomToolDefinition,
    CustomToolHandler, McpContentBlock, McpToolResult,
};
#[cfg(unix)]
use nsh_agent_mcp::{
    CatalogMcpServer, CatalogServerConfig, CatalogToolMode, CustomToolDefinition,
    CustomToolHandler, McpContentBlock, McpToolResult,
};
use nsh_ui_agent::catalog::{
    CommandCatalog, CommandDescriptor, CommandExecutor, ExecRefusal, ExecRequest, ExecResponse,
    ExecStep, ExecStepOutcome, ObserveMode,
};
use serde_json::{Value, json};

use crate::agent::Response;
use crate::agent::policy::{
    Policy, narrow_optional_allow_paths, normalize_ceiling, path_properties,
};
use crate::mcp::Backend;
use crate::session::{Registry, builtin};

const DEFAULT_PREVIEW_SIZE: u32 = 512;

/// Projects Cadio's authoritative [`Registry`] into [`nsh_ui_agent::catalog::CommandDescriptor`]
/// entries without inventing aliases or a second command vocabulary.
pub struct CadioCatalogAdapter {
    descriptors: Vec<CommandDescriptor>,
}

impl CadioCatalogAdapter {
    /// Builds an adapter directly from the given Cadio command [`Registry`].
    pub fn from_registry(registry: &Registry) -> Self {
        let descriptors = registry
            .commands()
            .iter()
            .map(|command| {
                let domain = command.id.split('.').next().unwrap_or("system").to_owned();
                let summary = if command.short.is_empty() {
                    command.label.to_owned()
                } else {
                    format!("{} ({})", command.label, command.short)
                };
                let params_schema = command.params_schema();
                let path_scoped = !path_properties(&params_schema).is_empty();
                CommandDescriptor {
                    id: command.id.to_owned(),
                    domain,
                    label: command.label.to_owned(),
                    summary,
                    params_schema,
                    result_schema: command.result_schema(),
                    mutating: command.records,
                    path_scoped,
                }
            })
            .collect();
        Self { descriptors }
    }

    /// Builds an adapter from Cadio's full built-in command registry.
    pub fn builtin() -> Self {
        let registry = Registry::new(builtin());
        Self::from_registry(&registry)
    }
}

impl CommandCatalog for CadioCatalogAdapter {
    fn descriptors(&self) -> Vec<CommandDescriptor> {
        self.descriptors.clone()
    }
}

/// Tracks per-session observation baselines and exported/captured artifact revisions
/// so `cadio_inspect` and `cadio_eval` can report delta-first body summaries and `sync:`
/// staleness markers.
#[derive(Debug, Default)]
struct SessionTracker {
    last_observed_revision: Option<u64>,
    last_bodies: BTreeMap<String, Value>,
    artifact_revisions: BTreeMap<String, u64>,
}

impl SessionTracker {
    fn record_artifact(&mut self, path: &str, revision: u64) {
        self.artifact_revisions.insert(path.to_owned(), revision);
    }

    fn stale_markers(&self, current_revision: u64) -> Vec<String> {
        self.artifact_revisions
            .iter()
            .filter(|&(_, &exported_rev)| current_revision > exported_rev)
            .map(|(path, &exported_rev)| {
                format!("stale({path}@rev{exported_rev} vs rev{current_revision})")
            })
            .collect()
    }

    fn build_observation(&mut self, doc: &Value, report: &Value, full: bool) -> Value {
        let revision = doc.get("revision").and_then(Value::as_u64).unwrap_or(0);
        let current_bodies = extract_body_map(doc);
        let stale = self.stale_markers(revision);

        let result = if full || self.last_observed_revision.is_none() {
            let bodies: Vec<Value> = current_bodies.values().cloned().collect();
            json!({
                "mode": if full { "full" } else { "delta" },
                "revision": revision,
                "bodies": bodies,
                "report": compact_report(report),
                "sync": stale,
            })
        } else {
            let mut changed = Vec::new();
            let mut unchanged_count = 0usize;
            for (id, summary) in &current_bodies {
                if self.last_bodies.get(id) == Some(summary) {
                    unchanged_count += 1;
                } else {
                    changed.push(summary.clone());
                }
            }
            let removed: Vec<String> = self
                .last_bodies
                .keys()
                .filter(|id| !current_bodies.contains_key(*id))
                .cloned()
                .collect();

            let mut obj = serde_json::Map::new();
            obj.insert("mode".to_owned(), json!("delta"));
            obj.insert("revision".to_owned(), json!(revision));
            obj.insert(
                "unchanged".to_owned(),
                json!(format!("{unchanged_count} bodies")),
            );
            obj.insert("unchanged_count".to_owned(), json!(unchanged_count));
            obj.insert("changed_bodies".to_owned(), Value::Array(changed));
            if !removed.is_empty() {
                obj.insert("removed_bodies".to_owned(), json!(removed));
            }
            obj.insert("report".to_owned(), compact_report(report));
            obj.insert("sync".to_owned(), json!(stale));
            Value::Object(obj)
        };

        self.last_observed_revision = Some(revision);
        self.last_bodies = current_bodies;
        result
    }
}

fn extract_body_map(doc: &Value) -> BTreeMap<String, Value> {
    let mut map = BTreeMap::new();
    let Some(features) = doc.get("features").and_then(Value::as_array) else {
        return map;
    };
    for feat in features {
        let Some(id) = feat.get("id").and_then(Value::as_str) else {
            continue;
        };
        if feat.get("hidden").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        // Retain full geometric/topological fields (`faces`, `edges`, `vertices`, `volume`,
        // `area`, `centroid`, `inertia`, `placement`, `constraints`, `datum`) so in-place
        // edits such as `doc.cut_hole` or `doc.fillet` are always detected as changed.
        map.insert(id.to_owned(), feat.clone());
    }
    map
}

fn compact_report(report: &Value) -> Value {
    json!({
        "source": report.get("source").cloned().unwrap_or(Value::Null),
        "bodies": report.get("bodies").cloned().unwrap_or(json!(0)),
        "faces": report.get("faces").cloned().unwrap_or(json!(0)),
        "edges": report.get("edges").cloned().unwrap_or(json!(0)),
        "volume": report.get("volume").cloned().unwrap_or(Value::Null),
        "area": report.get("area").cloned().unwrap_or(Value::Null),
    })
}

/// Message sent from the `CatalogMcpServer` worker thread back to the calling thread
/// that owns `&mut Backend`.
enum WorkerMessage {
    BackendCall {
        id: String,
        params: Value,
        if_revision: Option<u64>,
        allow_paths: Vec<PathBuf>,
        reply: mpsc::SyncSender<Response>,
    },
    Done(Option<Value>),
}

/// Thread-safe handle forwarding calls to the calling thread's `&mut Backend`.
#[derive(Clone)]
struct BackendHandle {
    to_owner: mpsc::Sender<WorkerMessage>,
    default_allow: Vec<PathBuf>,
    tracker: Arc<Mutex<SessionTracker>>,
}

impl BackendHandle {
    fn call(
        &self,
        id: &str,
        params: Value,
        if_revision: Option<u64>,
        allow_paths: Vec<PathBuf>,
    ) -> Response {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if self
            .to_owner
            .send(WorkerMessage::BackendCall {
                id: id.to_owned(),
                params,
                if_revision,
                allow_paths,
                reply: reply_tx,
            })
            .is_err()
        {
            return Response::refused("channel_closed", "MCP backend bridge closed");
        }
        reply_rx
            .recv()
            .unwrap_or_else(|_| Response::refused("channel_closed", "MCP backend did not reply"))
    }

    fn current_revision(&self) -> u64 {
        let resp = self.call("observe.document", json!({}), None, Vec::new());
        resp.result
            .as_ref()
            .and_then(|v| v.get("revision"))
            .and_then(Value::as_u64)
            .unwrap_or(0)
    }

    fn observe_doc_and_report(&self) -> (Value, Value) {
        let doc = self
            .call("observe.document", json!({}), None, Vec::new())
            .result
            .unwrap_or(Value::Null);
        let report = self
            .call("observe.report", json!({}), None, Vec::new())
            .result
            .unwrap_or(Value::Null);
        (doc, report)
    }

    fn record_export_if_applicable(
        &self,
        command_id: &str,
        params: &Value,
        result: Option<&Value>,
        revision: u64,
    ) {
        if command_id.starts_with("doc.export_")
            && let Some(path) = result
                .and_then(|v| v.get("path"))
                .and_then(Value::as_str)
                .or_else(|| params.get("path").and_then(Value::as_str))
            && let Ok(mut tracker) = self.tracker.lock()
        {
            tracker.record_artifact(path, revision);
        } else if command_id == "observe.review_sheet"
            && let Ok(mut tracker) = self.tracker.lock()
        {
            for key in ["sheet", "section"] {
                if let Some(path) = result
                    .and_then(|v| v.get(key))
                    .and_then(|v| v.get("path"))
                    .and_then(Value::as_str)
                {
                    tracker.record_artifact(path, revision);
                }
            }
        }
    }

    fn stale_markers(&self, revision: u64) -> Vec<String> {
        self.tracker
            .lock()
            .map(|t| t.stale_markers(revision))
            .unwrap_or_default()
    }
}

/// Adapts Cadio's [`Backend`] + `plan.run` to [`nsh_ui_agent::catalog::CommandExecutor`].
struct CadioExecutorAdapter {
    backend: BackendHandle,
}

impl CommandExecutor for CadioExecutorAdapter {
    fn execute(&self, request: &ExecRequest) -> ExecResponse {
        let steps = match request.normalized_steps() {
            Ok(s) => s,
            Err(refusal) => {
                let rev = self.backend.current_revision();
                return ExecResponse::refused(rev, None, refusal);
            }
        };

        let allow = self.backend.default_allow.clone();

        // Single command: invoke directly so single-step latency, journaling, and result shape
        // match direct registry dispatch 1:1.
        if steps.len() == 1 && request.strict {
            let step = &steps[0];
            let resp = self
                .backend
                .call(&step.id, step.params.clone(), request.if_revision, allow);
            let rev = self.backend.current_revision();
            if resp.ok {
                self.backend.record_export_if_applicable(
                    &step.id,
                    &step.params,
                    resp.result.as_ref(),
                    rev,
                );
                let observation = self.build_observation_for_mode(request.observe_mode);
                return ExecResponse::ok(
                    rev,
                    vec![ExecStepOutcome {
                        step: 0,
                        id: step.id.clone(),
                        ok: true,
                        result: resp.result,
                        refusal: None,
                    }],
                )
                .with_observation(observation)
                .with_sync(self.backend.stale_markers(rev));
            }
            return ExecResponse::refused(rev, Some(0), response_to_refusal(&resp))
                .with_sync(self.backend.stale_markers(rev));
        }

        // Multi-step batch: execute atomically via `plan.run` (enforces `if_revision`,
        // `allow_paths`, journaling, and full rollback on any failure).
        let plan_steps: Vec<Value> = steps
            .iter()
            .map(|s| json!({ "id": s.id, "params": s.params }))
            .collect();
        let allow_strings: Vec<String> = allow.iter().map(|p| p.display().to_string()).collect();
        let mut plan_params = serde_json::Map::new();
        plan_params.insert("steps".to_owned(), Value::Array(plan_steps));
        if let Some(if_rev) = request.if_revision {
            plan_params.insert("if_revision".to_owned(), json!(if_rev));
        }
        if !allow_strings.is_empty() {
            plan_params.insert("allow_paths".to_owned(), json!(allow_strings));
        }

        let plan_resp = self
            .backend
            .call("plan.run", Value::Object(plan_params), None, allow);
        let rev = self.backend.current_revision();
        if !plan_resp.ok {
            return ExecResponse::refused(rev, Some(0), response_to_refusal(&plan_resp))
                .with_sync(self.backend.stale_markers(rev));
        }

        let report = plan_resp.result.unwrap_or(Value::Null);
        let plan_ok = report.get("ok").and_then(Value::as_bool).unwrap_or(false);
        let plan_rev = report
            .get("document")
            .and_then(|d| d.get("revision"))
            .and_then(Value::as_u64)
            .unwrap_or(rev);

        if !plan_ok {
            let failed_at = report
                .get("failed_at")
                .and_then(Value::as_u64)
                .map(|n| n as usize);
            let refusal = extract_plan_refusal(&report);
            return ExecResponse::refused(plan_rev, failed_at, refusal)
                .with_sync(self.backend.stale_markers(plan_rev));
        }

        let report_steps = report.get("steps").and_then(Value::as_array);
        for (idx, step) in steps.iter().enumerate() {
            let step_entry = report_steps.and_then(|arr| arr.get(idx));
            let step_rev = step_entry
                .and_then(|s| s.get("revision"))
                .and_then(Value::as_u64)
                .unwrap_or(plan_rev);
            let step_result = step_entry.and_then(|s| s.get("result"));
            self.backend
                .record_export_if_applicable(&step.id, &step.params, step_result, step_rev);
        }

        let outcomes = extract_plan_outcomes(&report);
        let observation = self.build_observation_for_mode(request.observe_mode);
        ExecResponse::ok(plan_rev, outcomes)
            .with_observation(observation)
            .with_sync(self.backend.stale_markers(plan_rev))
    }
}

impl CadioExecutorAdapter {
    fn build_observation_for_mode(&self, mode: ObserveMode) -> Option<Value> {
        match mode {
            ObserveMode::None => None,
            ObserveMode::Delta | ObserveMode::Full => {
                let (doc, report) = self.backend.observe_doc_and_report();
                let full = mode == ObserveMode::Full;
                self.backend
                    .tracker
                    .lock()
                    .ok()
                    .map(|mut t| t.build_observation(&doc, &report, full))
            }
        }
    }
}

/// Host extension tool `cadio_eval`: evaluates a Rust DSL snippet or typed step batch in one
/// atomic transaction with pre-validated `out[]` exports and inline PNG preview blocks.
struct CadioEvalTool {
    backend: BackendHandle,
}

impl CustomToolHandler for CadioEvalTool {
    fn definition(&self) -> CustomToolDefinition {
        CustomToolDefinition::new(
            "cadio_eval",
            "Evaluate a Cadio Rust DSL source (`dsl`) or command batch (`steps`) in one atomic transaction, optionally exporting files (`out`) inside `allow_paths` and returning `.png` captures inline.",
            json!({
                "type": "object",
                "properties": {
                    "dsl": { "type": "string", "description": "Cadio Rust DSL source (mutually exclusive with `steps`)." },
                    "steps": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["id"],
                            "properties": {
                                "id": { "type": "string" },
                                "params": { "type": "object" }
                            },
                            "additionalProperties": false
                        },
                        "description": "Ordered registry command steps executed atomically."
                    },
                    "if_revision": { "type": "integer", "minimum": 0 },
                    "strict": { "type": "boolean", "default": true },
                    "out": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Absolute output paths (.step, .stl, .3mf, .gltf, .glb, .svg, .pdf, .dxf, .png) inside `allow_paths`."
                    },
                    "view": {
                        "type": "string",
                        "enum": ["front", "right", "top", "iso"]
                    },
                    "size": { "type": "integer", "minimum": 16, "maximum": 4096, "default": 512 },
                    "allow_paths": { "type": "array", "items": { "type": "string" } }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(json!({
            "readOnlyHint": false,
            "destructiveHint": true,
            "idempotentHint": false,
            "openWorldHint": false
        }))
    }

    fn call(&self, arguments: Value) -> Result<McpToolResult, String> {
        let allow_paths = match narrow_optional_allow_paths(
            &self.backend.default_allow,
            arguments.get("allow_paths"),
        ) {
            Ok(paths) => paths,
            Err(message) => {
                let rev = self.backend.current_revision();
                let resp =
                    ExecResponse::refused(rev, None, ExecRefusal::new("path_refused", message));
                return Ok(McpToolResult::json(&resp));
            }
        };

        let out_paths: Vec<String> = arguments
            .get("out")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();

        // 1. Validate EVERY requested `out[]` path against `allow_paths` BEFORE any mutation.
        if !out_paths.is_empty() {
            let policy = Policy::new(allow_paths.clone());
            if let Err(message) = policy.check_paths(out_paths.clone()) {
                let rev = self.backend.current_revision();
                let resp =
                    ExecResponse::refused(rev, None, ExecRefusal::new("path_refused", message));
                return Ok(McpToolResult::json(&resp));
            }
            for path in &out_paths {
                if export_kind_for_path(Path::new(path)).is_none() {
                    let rev = self.backend.current_revision();
                    let resp = ExecResponse::refused(
                        rev,
                        None,
                        ExecRefusal::new(
                            "invalid_params",
                            format!("Unsupported output extension in `out`: `{path}`"),
                        ),
                    );
                    return Ok(McpToolResult::json(&resp));
                }
            }
        }

        let dsl = arguments.get("dsl").and_then(Value::as_str);
        let raw_steps = arguments.get("steps").and_then(Value::as_array);
        if dsl.is_some() && raw_steps.is_some() {
            let rev = self.backend.current_revision();
            return Ok(McpToolResult::json(&ExecResponse::refused(
                rev,
                None,
                ExecRefusal::new(
                    "invalid_params",
                    "Provide either `dsl` or `steps`, not both",
                ),
            )));
        }

        let strict = arguments
            .get("strict")
            .and_then(Value::as_bool)
            .unwrap_or(true);

        // 2. Lower DSL (if provided) and evaluate declared design rules in strict mode BEFORE
        //    mutating the document or writing any files.
        let lowered_dsl_doc = if let Some(source) = dsl {
            match cadio_design::eval_rust_dsl(source) {
                Ok(evaluated) => {
                    if strict && let Err(refusal) = check_dsl_rules(&evaluated) {
                        let rev = self.backend.current_revision();
                        return Ok(McpToolResult::json(&ExecResponse::refused(
                            rev, None, refusal,
                        )));
                    }
                    Some(evaluated.document)
                }
                Err(err) => {
                    let rev = self.backend.current_revision();
                    return Ok(McpToolResult::json(&ExecResponse::refused(
                        rev,
                        None,
                        ExecRefusal::new("invalid_params", format!("DSL evaluation failed: {err}")),
                    )));
                }
            }
        } else {
            None
        };

        let steps: Vec<ExecStep> = if let Some(arr) = raw_steps {
            let mut parsed = Vec::with_capacity(arr.len());
            for item in arr {
                match serde_json::from_value::<ExecStep>(item.clone()) {
                    Ok(step) => parsed.push(step),
                    Err(err) => {
                        let rev = self.backend.current_revision();
                        return Ok(McpToolResult::json(&ExecResponse::refused(
                            rev,
                            None,
                            ExecRefusal::new("invalid_params", format!("Invalid step: {err}")),
                        )));
                    }
                }
            }
            parsed
        } else {
            Vec::new()
        };

        // Allowlist only pure `observe.*` and checkpointed `doc.*` modeling commands inside
        // `cadio_eval.steps` so disk writes go through `out[]` atomic staging, non-checkpointed
        // session state (pending construction, interactive sketch, view/selection, channel control,
        // indirect dispatch, lifecycle/history) cannot leak past rollback, and every applied step
        // maps cleanly to document undo.
        if let Some((idx, step)) = steps
            .iter()
            .enumerate()
            .find(|(_, s)| !is_allowed_eval_step_command(&s.id))
        {
            let rev = self.backend.current_revision();
            return Ok(McpToolResult::json(&ExecResponse::refused(
                rev,
                Some(idx),
                ExecRefusal::new(
                    "invalid_params",
                    format!(
                        "Command `{}` cannot run inside atomic `cadio_eval.steps` (only \
                         checkpointed `doc.*` modeling commands and `observe.*` are allowed; \
                         file exports belong in `out[]`, and pending-construction, interactive, \
                         or lifecycle commands must be called via `cmd_exec`)",
                        step.id
                    ),
                ),
            )));
        }

        let if_revision = arguments.get("if_revision").and_then(Value::as_u64);
        let size = arguments
            .get("size")
            .and_then(Value::as_u64)
            .map(|n| (n as u32).clamp(16, 4096))
            .unwrap_or(DEFAULT_PREVIEW_SIZE);
        let view = arguments.get("view").and_then(Value::as_str);
        if let Some(view_name) = view
            && !matches!(view_name, "front" | "right" | "top" | "iso")
        {
            let rev = self.backend.current_revision();
            return Ok(McpToolResult::json(&ExecResponse::refused(
                rev,
                None,
                ExecRefusal::new(
                    "invalid_params",
                    format!(
                        "Unsupported preview view `{view_name}`; supported views are \
                         `front`, `right`, `top`, `iso`"
                    ),
                ),
            )));
        }

        // Snapshot rollback state BEFORE mutating so any mid-DSL or fused-output failure rolls
        // back both disk outputs and document mutations atomically without touching saved-file
        // persistence metadata or resetting session revision.
        let pre_doc = self
            .backend
            .call("observe.document", json!({}), None, Vec::new())
            .result
            .unwrap_or(Value::Null);
        let pre_undo_depth = pre_doc
            .get("undo_depth")
            .and_then(Value::as_u64)
            .unwrap_or(0);

        // 3. Execute DSL (replaying each lowered record on the current session while mapping
        //    symbolic record IDs -> runtime feature IDs so revision advances monotonically and
        //    saved-file metadata stays untouched) or step batch (via `plan.run`).
        let mut step_outcomes = Vec::new();
        let mut applied_step_count = 0usize;
        if let Some(doc_program) = lowered_dsl_doc {
            let dsl_unit = doc_program.units.as_str();
            if let Some(session_unit) = pre_doc.get("unit").and_then(Value::as_str)
                && session_unit != dsl_unit
            {
                let rev = self.backend.current_revision();
                return Ok(McpToolResult::json(&ExecResponse::refused(
                    rev,
                    Some(0),
                    ExecRefusal::new(
                        "invalid_params",
                        format!(
                            "DSL evaluates in `{dsl_unit}` but the active document uses \
                             `{session_unit}`; switch document units to `{dsl_unit}` before \
                             evaluating DSL"
                        ),
                    ),
                )));
            }
            let mut expected_rev = if let Some(req_rev) = if_revision {
                let current = self.backend.current_revision();
                if current != req_rev {
                    return Ok(McpToolResult::json(&ExecResponse::refused(
                        current,
                        Some(0),
                        ExecRefusal::new(
                            "stale_revision",
                            format!("Expected revision {req_rev}, current revision is {current}"),
                        ),
                    )));
                }
                req_rev
            } else {
                self.backend.current_revision()
            };

            let mut id_map: BTreeMap<String, String> = BTreeMap::new();
            for (idx, rec) in doc_program.program.iter().enumerate() {
                let mut params = rec.params.clone();
                rewrite_dsl_ids(&mut params, &id_map);
                let resp = self.backend.call(
                    &rec.command,
                    params,
                    Some(expected_rev),
                    allow_paths.clone(),
                );
                if !resp.ok {
                    let mut refusal = response_to_refusal(&resp);
                    if let Err(rb_err) = rollback_eval_document(
                        &self.backend,
                        pre_undo_depth,
                        applied_step_count,
                        expected_rev,
                    ) {
                        refusal.message =
                            format!("{} (rollback incomplete: {rb_err})", refusal.message);
                    }
                    let rev = self.backend.current_revision();
                    return Ok(McpToolResult::json(&ExecResponse::refused(
                        rev,
                        Some(idx),
                        refusal,
                    )));
                }
                applied_step_count += 1;
                if let Some(created_id) = resp
                    .result
                    .as_ref()
                    .and_then(|v| v.get("id"))
                    .and_then(Value::as_str)
                {
                    id_map.insert(rec.id.clone(), created_id.to_owned());
                }
                expected_rev = self.backend.current_revision();
                step_outcomes.push(ExecStepOutcome {
                    step: idx,
                    id: rec.command.clone(),
                    ok: true,
                    result: resp.result,
                    refusal: None,
                });
            }
        } else if !steps.is_empty() {
            let plan_steps: Vec<Value> = steps
                .iter()
                .map(|s| json!({ "id": s.id, "params": s.params }))
                .collect();
            let allow_strings: Vec<String> = allow_paths
                .iter()
                .map(|p| p.display().to_string())
                .collect();
            let mut plan_params = serde_json::Map::new();
            plan_params.insert("steps".to_owned(), Value::Array(plan_steps));
            if let Some(if_rev) = if_revision {
                plan_params.insert("if_revision".to_owned(), json!(if_rev));
            }
            if !allow_strings.is_empty() {
                plan_params.insert("allow_paths".to_owned(), json!(allow_strings));
            }
            let plan_resp = self.backend.call(
                "plan.run",
                Value::Object(plan_params),
                None,
                allow_paths.clone(),
            );
            let rev = self.backend.current_revision();
            if !plan_resp.ok {
                return Ok(McpToolResult::json(&ExecResponse::refused(
                    rev,
                    Some(0),
                    response_to_refusal(&plan_resp),
                )));
            }
            let report = plan_resp.result.unwrap_or(Value::Null);
            if report.get("ok").and_then(Value::as_bool) != Some(true) {
                let failed_at = report
                    .get("failed_at")
                    .and_then(Value::as_u64)
                    .map(|n| n as usize);
                let plan_rev = report
                    .get("document")
                    .and_then(|d| d.get("revision"))
                    .and_then(Value::as_u64)
                    .unwrap_or(rev);
                return Ok(McpToolResult::json(&ExecResponse::refused(
                    plan_rev,
                    failed_at,
                    extract_plan_refusal(&report),
                )));
            }
            applied_step_count = steps.len();
            step_outcomes = extract_plan_outcomes(&report);
        } else if let Some(expected_rev) = if_revision {
            let current = self.backend.current_revision();
            if current != expected_rev {
                return Ok(McpToolResult::json(&ExecResponse::refused(
                    current,
                    Some(0),
                    ExecRefusal::new(
                        "stale_revision",
                        format!("Expected revision {expected_rev}, current revision is {current}"),
                    ),
                )));
            }
        }

        let current_rev = self.backend.current_revision();

        // 4. Execute fused `out[]` exports & PNG captures into sibling staged files so any
        //    failure rolls back both staged disk files and document mutations atomically.
        let mut staged_outputs: Vec<(PathBuf, PathBuf, &'static str)> = Vec::new();
        let mut png_blocks = Vec::new();
        let mut output_failure: Option<ExecRefusal> = None;

        for (idx, path) in out_paths.iter().enumerate() {
            let dest = PathBuf::from(path);
            let Some(kind) = export_kind_for_path(&dest) else {
                continue;
            };
            let Some(staged) = sibling_staged_path(&dest, idx) else {
                output_failure = Some(ExecRefusal::new(
                    "invalid_params",
                    format!("Output path has no parent directory: `{path}`"),
                ));
                break;
            };
            let staged_str = staged.display().to_string();
            match kind {
                OutKind::Command(cmd_id) => {
                    let resp = self.backend.call(
                        cmd_id,
                        json!({ "path": staged_str }),
                        None,
                        allow_paths.clone(),
                    );
                    if !resp.ok {
                        let _ = std::fs::remove_file(&staged);
                        output_failure = Some(response_to_refusal(&resp));
                        break;
                    }
                    staged_outputs.push((staged, dest, cmd_id));
                }
                OutKind::Png => {
                    if let Some(view_name) = view {
                        let view_resp = self.backend.call(
                            "view.named",
                            json!({ "name": view_name }),
                            None,
                            Vec::new(),
                        );
                        if !view_resp.ok {
                            output_failure = Some(response_to_refusal(&view_resp));
                            break;
                        }
                    }
                    let cap_resp = self.backend.call(
                        "view.capture",
                        json!({ "width": size, "height": size }),
                        None,
                        allow_paths.clone(),
                    );
                    if !cap_resp.ok {
                        output_failure = Some(response_to_refusal(&cap_resp));
                        break;
                    }
                    let b64 = cap_resp
                        .result
                        .as_ref()
                        .and_then(|v| v.get("data"))
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let png_bytes = match decode_base64(b64) {
                        Ok(bytes) => bytes,
                        Err(err) => {
                            output_failure = Some(ExecRefusal::new(
                                "internal_error",
                                format!("Failed to decode captured PNG from `view.capture`: {err}"),
                            ));
                            break;
                        }
                    };
                    if let Err(err) = std::fs::write(&staged, &png_bytes) {
                        let _ = std::fs::remove_file(&staged);
                        output_failure = Some(ExecRefusal::new(
                            "io_error",
                            format!("Failed to write captured PNG to `{path}`: {err}"),
                        ));
                        break;
                    }
                    staged_outputs.push((staged, dest, "view.capture"));
                    png_blocks.push(McpContentBlock::png(png_bytes));
                }
            }
        }

        if let Some(mut refusal) = output_failure {
            for (staged, _, _) in &staged_outputs {
                let _ = std::fs::remove_file(staged);
            }
            if let Err(rb_err) = rollback_eval_document(
                &self.backend,
                pre_undo_depth,
                applied_step_count,
                current_rev,
            ) {
                refusal.message = format!("{} (rollback incomplete: {rb_err})", refusal.message);
            }
            let rev = self.backend.current_revision();
            return Ok(McpToolResult::json(&ExecResponse::refused(
                rev, None, refusal,
            )));
        }

        // All exports & captures succeeded: atomically promote staged files while backing up any
        // pre-existing destination files so a mid-promotion error restores originals intact.
        let mut exported = Vec::with_capacity(staged_outputs.len());
        let mut promoted: Vec<(PathBuf, Option<PathBuf>)> =
            Vec::with_capacity(staged_outputs.len());
        for (idx, (staged, dest, cmd_id)) in staged_outputs.iter().enumerate() {
            let backup = if dest.is_file() {
                if let Some(bak) = sibling_backup_path(dest, idx) {
                    if let Err(err) = std::fs::rename(dest, &bak) {
                        restore_promoted_outputs(&promoted, &staged_outputs[idx..]);
                        let mut message = format!("Failed to back up `{}`: {err}", dest.display());
                        if let Err(rb_err) = rollback_eval_document(
                            &self.backend,
                            pre_undo_depth,
                            applied_step_count,
                            current_rev,
                        ) {
                            message = format!("{message} (rollback incomplete: {rb_err})");
                        }
                        let rev = self.backend.current_revision();
                        return Ok(McpToolResult::json(&ExecResponse::refused(
                            rev,
                            None,
                            ExecRefusal::new("io_error", message),
                        )));
                    }
                    Some(bak)
                } else {
                    None
                }
            } else {
                None
            };

            if let Err(err) = std::fs::rename(staged, dest) {
                if let Some(ref bak) = backup {
                    let _ = std::fs::rename(bak, dest);
                }
                restore_promoted_outputs(&promoted, &staged_outputs[idx..]);
                let mut message = format!("Failed to finalize `{}`: {err}", dest.display());
                if let Err(rb_err) = rollback_eval_document(
                    &self.backend,
                    pre_undo_depth,
                    applied_step_count,
                    current_rev,
                ) {
                    message = format!("{message} (rollback incomplete: {rb_err})");
                }
                let rev = self.backend.current_revision();
                return Ok(McpToolResult::json(&ExecResponse::refused(
                    rev,
                    None,
                    ExecRefusal::new("io_error", message),
                )));
            }
            promoted.push((dest.clone(), backup));
            let dest_str = dest.display().to_string();
            if let Ok(mut tracker) = self.backend.tracker.lock() {
                tracker.record_artifact(&dest_str, current_rev);
            }
            exported.push(json!({ "path": dest_str, "command": cmd_id }));
        }
        // Promotion fully succeeded: remove backup copies.
        for (_, backup) in promoted {
            if let Some(bak) = backup {
                let _ = std::fs::remove_file(bak);
            }
        }

        // 5. Build compact delta observation + sync markers + inline PNG blocks.
        let (doc, report) = self.backend.observe_doc_and_report();
        let obs = self
            .backend
            .tracker
            .lock()
            .ok()
            .map(|mut t| t.build_observation(&doc, &report, false));

        let payload = json!({
            "ok": true,
            "revision": current_rev,
            "steps": step_outcomes,
            "exported": exported,
            "observation": obs,
            "sync": self.backend.stale_markers(current_rev),
        });
        let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
        let mut blocks = Vec::with_capacity(1 + png_blocks.len());
        blocks.push(McpContentBlock::text(text));
        blocks.extend(png_blocks);
        Ok(McpToolResult::blocks(blocks))
    }
}

/// Host extension tool `cadio_inspect`: read-only delta-first body observation, optional
/// single-part drill-down, and `sync:` staleness markers.
struct CadioInspectTool {
    backend: BackendHandle,
}

impl CustomToolHandler for CadioInspectTool {
    fn definition(&self) -> CustomToolDefinition {
        CustomToolDefinition::new(
            "cadio_inspect",
            "Inspect the current document with delta-first body summaries (collapsing unchanged healthy bodies), optional single-part drill-down (`id`), and `sync:` artifact staleness markers.",
            json!({
                "type": "object",
                "properties": {
                    "mode": {
                        "type": "string",
                        "enum": ["delta", "full"],
                        "default": "delta",
                        "description": "Observation verbosity (`delta` collapses unchanged bodies; `full` lists all bodies)."
                    },
                    "id": {
                        "type": "string",
                        "description": "Optional body/feature ID to drill down into exact measurements."
                    }
                },
                "additionalProperties": false
            }),
        )
        .with_annotations(json!({
            "readOnlyHint": true,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false
        }))
    }

    fn call(&self, arguments: Value) -> Result<McpToolResult, String> {
        let full = arguments.get("mode").and_then(Value::as_str) == Some("full");
        let target_id = arguments.get("id").and_then(Value::as_str);

        let (doc, report) = self.backend.observe_doc_and_report();
        let mut summary = self
            .backend
            .tracker
            .lock()
            .ok()
            .map(|mut t| t.build_observation(&doc, &report, full))
            .unwrap_or_else(|| json!({ "revision": 0, "sync": [] }));

        if let Some(id) = target_id {
            // Read-only ID-aware drill-down using the exact `FeatureInfo` already returned by
            // `observe.document` (faces, edges, vertices, volume, area, centroid, inertia,
            // placement, constraints, datum) without mutating selection.
            let found = doc
                .get("features")
                .and_then(Value::as_array)
                .and_then(|feats| {
                    feats
                        .iter()
                        .find(|f| f.get("id").and_then(Value::as_str) == Some(id))
                        .cloned()
                });
            if let Some(obj) = summary.as_object_mut() {
                obj.insert(
                    "part".to_owned(),
                    found.unwrap_or_else(|| {
                        json!({
                            "kind": "not_found",
                            "message": format!("No feature with id `{id}`"),
                        })
                    }),
                );
            }
        }

        Ok(McpToolResult::json(&summary))
    }
}

enum OutKind {
    Command(&'static str),
    Png,
}

fn check_dsl_rules(evaluated: &cadio_design::EvaluatedDesign) -> Result<(), ExecRefusal> {
    let has_rules = evaluated.parts.iter().any(|p| !p.rules().is_empty())
        || evaluated.assemblies.iter().any(|a| !a.fits().is_empty());
    if !has_rules {
        return Ok(());
    }
    let mut bodies = BTreeMap::new();
    for part in &evaluated.parts {
        match part.body() {
            Ok(body) => {
                bodies.insert(part.name().to_owned(), body);
            }
            Err(refusal) => {
                return Err(ExecRefusal::new("refused", refusal.reason));
            }
        }
    }
    let context = cadio_design::Context {
        kernel: cadio_kernel::VERSION.to_owned(),
        units: cadio_model::Unit::Millimetre,
        tolerance: cadio_model::Tolerance::default(),
    };
    let report = cadio_design::rules::check_with_assembly(
        &evaluated.parts,
        &bodies,
        &[],
        &context,
        &evaluated.assemblies,
    );
    let failures: Vec<String> = report
        .findings
        .iter()
        .filter(|f| f.outcome != cadio_design::Outcome::Ok)
        .map(cadio_design::Finding::line)
        .collect();
    if failures.is_empty() {
        Ok(())
    } else {
        Err(ExecRefusal::new("rule_failed", failures.join("; ")))
    }
}

fn rewrite_dsl_ids(value: &mut Value, id_map: &BTreeMap<String, String>) {
    match value {
        Value::String(s) => {
            if let Some(actual) = id_map.get(s.as_str()) {
                *s = actual.clone();
            } else if let Some((prefix, rest)) = s.split_once(':')
                && let Some(actual) = id_map.get(prefix)
            {
                *s = format!("{actual}:{rest}");
            }
        }
        Value::Array(items) => {
            for item in items {
                rewrite_dsl_ids(item, id_map);
            }
        }
        Value::Object(map) => {
            for inner in map.values_mut() {
                rewrite_dsl_ids(inner, id_map);
            }
        }
        _ => {}
    }
}

fn rollback_eval_document(
    backend: &BackendHandle,
    pre_undo_depth: u64,
    step_count: usize,
    mut expected_rev: u64,
) -> Result<(), String> {
    // Use document-only `doc.undo` (never source-aware `edit.undo`/`design.undo`) and guard
    // every undo with `if_revision: Some(expected_rev)` so intervening human edits on
    // `Backend::Live` halt rollback cleanly and report incomplete rollback instead of undoing
    // unrelated work or silently swallowing a refusal.
    for _ in 0..step_count {
        let doc = backend
            .call("observe.document", json!({}), None, Vec::new())
            .result
            .unwrap_or(Value::Null);
        let depth = doc.get("undo_depth").and_then(Value::as_u64).unwrap_or(0);
        let cur_rev = doc.get("revision").and_then(Value::as_u64).unwrap_or(0);
        if depth <= pre_undo_depth {
            return Ok(());
        }
        if cur_rev != expected_rev {
            return Err(format!(
                "concurrent document edit detected (expected rev {expected_rev}, found rev {cur_rev})"
            ));
        }
        let undo_resp = backend.call("doc.undo", json!({}), Some(expected_rev), Vec::new());
        if !undo_resp.ok {
            return Err(response_to_refusal(&undo_resp).message);
        }
        expected_rev = backend.current_revision();
    }
    Ok(())
}

fn restore_promoted_outputs(
    promoted: &[(PathBuf, Option<PathBuf>)],
    remaining_staged: &[(PathBuf, PathBuf, &'static str)],
) {
    for (staged, _, _) in remaining_staged {
        let _ = std::fs::remove_file(staged);
    }
    for (dest, backup) in promoted.iter().rev() {
        if let Some(bak) = backup {
            let _ = std::fs::rename(bak, dest);
        } else {
            let _ = std::fs::remove_file(dest);
        }
    }
}

fn sibling_staged_path(dest: &Path, idx: usize) -> Option<PathBuf> {
    let parent = dest.parent()?;
    let ext = dest.extension().and_then(|e| e.to_str()).unwrap_or("tmp");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    Some(parent.join(format!(
        ".cadio-stage-{}-{nanos}-{idx}.{ext}",
        std::process::id()
    )))
}

fn sibling_backup_path(dest: &Path, idx: usize) -> Option<PathBuf> {
    let parent = dest.parent()?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    Some(parent.join(format!(".cadio-bak-{}-{nanos}-{idx}", std::process::id())))
}

fn export_kind_for_path(path: &Path) -> Option<OutKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "step" | "stp" => Some(OutKind::Command("doc.export_step")),
        "stl" => Some(OutKind::Command("doc.export_stl")),
        "3mf" => Some(OutKind::Command("doc.export_3mf")),
        "glb" | "gltf" => Some(OutKind::Command("doc.export_gltf")),
        "svg" => Some(OutKind::Command("doc.export_svg")),
        "pdf" => Some(OutKind::Command("doc.export_pdf")),
        "dxf" => Some(OutKind::Command("doc.export_dxf")),
        "png" => Some(OutKind::Png),
        _ => None,
    }
}

fn response_to_refusal(resp: &Response) -> ExecRefusal {
    let kind = resp
        .error
        .as_ref()
        .and_then(|e| e.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("refused");
    let message = resp
        .error
        .as_ref()
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("Command refused");
    ExecRefusal::new(kind, message)
}

fn extract_plan_refusal(report: &Value) -> ExecRefusal {
    if let Some(steps) = report.get("steps").and_then(Value::as_array)
        && let Some(failed) = steps
            .iter()
            .rev()
            .find(|s| s.get("ok").and_then(Value::as_bool) == Some(false))
        && let Some(err) = failed.get("error")
    {
        let kind = err.get("kind").and_then(Value::as_str).unwrap_or("refused");
        let message = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Plan step refused");
        return ExecRefusal::new(kind, message);
    }
    ExecRefusal::new("refused", "Plan execution failed")
}

fn extract_plan_outcomes(report: &Value) -> Vec<ExecStepOutcome> {
    report
        .get("steps")
        .and_then(Value::as_array)
        .map(|steps| {
            steps
                .iter()
                .enumerate()
                .map(|(i, s)| ExecStepOutcome {
                    step: s
                        .get("index")
                        .and_then(Value::as_u64)
                        .map(|n| n as usize)
                        .unwrap_or(i),
                    id: s
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    ok: s.get("ok").and_then(Value::as_bool).unwrap_or(false),
                    result: s.get("result").cloned(),
                    refusal: None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Runs the compact progressive-disclosure MCP stdio loop (`cmd_catalog`, `cmd_exec`,
/// `cadio_eval`, `cadio_inspect`) backed by `nsh_agent_mcp::CatalogMcpServer`.
pub fn serve_compact<R: BufRead, W: Write>(
    mut input: R,
    mut output: W,
    backend: &mut Backend,
    allow: &[PathBuf],
) -> std::io::Result<()> {
    let catalog = Arc::new(CadioCatalogAdapter::builtin());
    let (to_worker_tx, to_worker_rx) = mpsc::channel::<Value>();
    let (from_worker_tx, from_worker_rx) = mpsc::channel::<WorkerMessage>();

    let handle = BackendHandle {
        to_owner: from_worker_tx.clone(),
        default_allow: normalize_ceiling(allow),
        tracker: Arc::new(Mutex::new(SessionTracker::default())),
    };
    let executor = Arc::new(CadioExecutorAdapter {
        backend: handle.clone(),
    });
    let eval_tool = Arc::new(CadioEvalTool {
        backend: handle.clone(),
    });
    let inspect_tool = Arc::new(CadioInspectTool { backend: handle });

    let worker = std::thread::spawn(move || {
        let config = CatalogServerConfig::default()
            .with_server_info("cadio", env!("CARGO_PKG_VERSION"))
            .with_mode(CatalogToolMode::Compact);
        let mut server = CatalogMcpServer::with_config(catalog, executor, config);
        let _ = server.register_extension(eval_tool);
        let _ = server.register_extension(inspect_tool);

        while let Ok(message) = to_worker_rx.recv() {
            let mut reply = server.handle_message(message);
            if let Some(ref mut resp) = reply {
                crate::mcp::hoist_cmd_exec_images(resp);
            }
            if from_worker_tx.send(WorkerMessage::Done(reply)).is_err() {
                break;
            }
        }
    });

    let mut line = String::new();
    let loop_result = loop {
        line.clear();
        match input.read_line(&mut line) {
            Ok(0) => break Ok(()),
            Ok(_) => {}
            Err(err) => break Err(err),
        }
        if line.trim().is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(&line) {
            Ok(val) => val,
            Err(err) => {
                let answer = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("not JSON: {err}") }
                });
                if let Err(io_err) = writeln!(output, "{answer}").and_then(|()| output.flush()) {
                    break Err(io_err);
                }
                continue;
            }
        };

        if to_worker_tx.send(message).is_err() {
            break Ok(());
        }

        let reply = loop {
            match from_worker_rx.recv() {
                Ok(WorkerMessage::BackendCall {
                    id,
                    params,
                    if_revision,
                    allow_paths,
                    reply,
                }) => {
                    let resp = backend.call(&id, params, if_revision, allow_paths);
                    let _ = reply.send(resp);
                }
                Ok(WorkerMessage::Done(reply)) => break reply,
                Err(_) => break None,
            }
        };

        if let Some(resp) = reply
            && let Err(io_err) = writeln!(output, "{resp}").and_then(|()| output.flush())
        {
            break Err(io_err);
        }
    };

    drop(to_worker_tx);
    let _ = worker.join();
    loop_result
}

/// Pure-Rust RFC 4648 standard base64 decoder (zero external dependencies, no panics).
pub(crate) fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !bytes.len().is_multiple_of(4) {
        return Err("base64 length must be a multiple of 4".to_owned());
    }
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let (chunks, _) = bytes.as_chunks::<4>();
    for chunk in chunks {
        let a = b64_val(chunk[0])?;
        let b = b64_val(chunk[1])?;
        let c = if chunk[2] == b'=' {
            None
        } else {
            Some(b64_val(chunk[2])?)
        };
        let d = if chunk[3] == b'=' {
            None
        } else {
            Some(b64_val(chunk[3])?)
        };
        out.push((a << 2) | (b >> 4));
        if let Some(cv) = c {
            out.push((b << 4) | (cv >> 2));
            if let Some(dv) = d {
                out.push((cv << 6) | dv);
            }
        }
    }
    Ok(out)
}

fn b64_val(b: u8) -> Result<u8, String> {
    match b {
        b'A'..=b'Z' => Ok(b - b'A'),
        b'a'..=b'z' => Ok(b - b'a' + 26),
        b'0'..=b'9' => Ok(b - b'0' + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        other => Err(format!("invalid base64 byte: {other}")),
    }
}

fn is_allowed_eval_step_command(id: &str) -> bool {
    if id.starts_with("observe.") {
        return true;
    }
    id.starts_with("doc.")
        && !id.starts_with("doc.export_")
        && !matches!(
            id,
            "doc.save"
                | "doc.save_as"
                | "doc.new"
                | "doc.open"
                | "doc.load_text"
                | "doc.apply_rust_dsl"
                | "doc.recover"
                | "doc.discard_recovery"
                | "doc.undo"
                | "doc.rollback"
                | "doc.redo"
                | "doc.begin"
                | "doc.begin_body"
                | "doc.begin_cylinder"
                | "doc.set_pending_param"
                | "doc.preview_body_size"
                | "doc.commit_body"
                | "doc.cancel_body"
        )
}
