//! Running a request: the part that is the same whether a window or no window owns the session.

use crate::time::Instant;
use std::sync::{Arc, Mutex};

use crate::session::{Registry, Session, UiSnapshot};

use super::journal::{self, Entry, Journal};
use super::policy::{Policy, intersect_allow_paths, parse_allow_paths};
use super::{AgentState, Request, Response};

/// What answers a request, and the only place a decision is made: the policy, the stop, the revision
/// precondition, the journal. A window and a headless host share it, so the two cannot drift into
/// answering differently.
pub struct AgentCore {
    journal: Journal,
    state: Arc<Mutex<AgentState>>,
    calls: u64,
}

impl Default for AgentCore {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentCore {
    pub fn new() -> Self {
        Self {
            journal: Journal::default(),
            state: Arc::new(Mutex::new(AgentState::default())),
            calls: 0,
        }
    }

    /// Seed an inner `AgentCore` from an outer `AgentState` so nested plan steps preserve
    /// outer channel metadata and `agent.journal` history.
    pub fn from_state(state: AgentState) -> Self {
        let mut journal = Journal::default();
        for entry in state.journal.iter().rev().cloned() {
            journal.record(entry);
        }
        let calls = state.calls;
        Self {
            journal,
            state: Arc::new(Mutex::new(state)),
            calls,
        }
    }

    /// The channel's own account, for `agent.status` and the window's status line.
    pub fn state(&self) -> Arc<Mutex<AgentState>> {
        Arc::clone(&self.state)
    }

    /// The record, newest first.
    pub fn journal(&self) -> Vec<Entry> {
        self.journal.entries().iter().cloned().collect()
    }

    /// Mark the channel as listening, with where it lives.
    pub fn listening(&self, socket: Option<String>, token_path: Option<String>) {
        if let Ok(mut state) = self.state.lock() {
            state.listening = socket.is_some();
            state.socket = socket;
            state.token_path = token_path;
        }
    }

    /// How many clients are connected right now.
    pub fn clients(&self, clients: usize) {
        if let Ok(mut state) = self.state.lock() {
            state.clients = clients;
        }
    }

    /// Record a structured spatial viewport pin annotation on the observable channel state.
    pub fn record_pin_annotation(&self, annotation: super::PinAnnotation) {
        const MAX_PIN_ANNOTATIONS: usize = 64;
        if let Ok(mut state) = self.state.lock() {
            state.pin_annotations.push(annotation);
            if state.pin_annotations.len() > MAX_PIN_ANNOTATIONS {
                let overflow = state.pin_annotations.len() - MAX_PIN_ANNOTATIONS;
                state.pin_annotations.drain(..overflow);
            }
        }
    }

    /// Snapshot of all spatial pin annotations currently recorded on the channel.
    pub fn pin_annotations(&self) -> Vec<super::PinAnnotation> {
        self.state
            .lock()
            .map(|state| state.pin_annotations.clone())
            .unwrap_or_default()
    }

    /// The checks a request must pass before anything runs: the stop, the path policy, the revision.
    ///
    /// Separated from [`AgentCore::answer`] so a window can run the command through its own dispatch —
    /// the same path a person's click takes, with the panes, the pointer and the text buffer that only
    /// a window has — and still be refused for the same reasons and recorded in the same journal.
    pub fn begin(
        &mut self,
        session: &mut Session,
        registry: &Registry,
        request: &Request,
    ) -> Decision {
        // A stop is a boundary, not an interrupt: what has not started does not start.
        if session.take_stop() {
            return Decision::Refuse(Response::refused(
                "stopped",
                "stopped before this command started; nothing was applied",
            ));
        }

        // The boundary first: a call that may not touch a path does not get to try. What counts as a
        // path comes from the command's own schema, never from the shape of the parameter name.
        let schema = registry
            .commands()
            .iter()
            .find(|command| command.id == request.id)
            .map(|command| command.params_schema())
            .unwrap_or(serde_json::Value::Null);
        let policy = Policy::new(request.allow_paths.clone());
        if let Err(message) = policy.check_command(&schema, &request.params, &request.id, session) {
            return Decision::Refuse(Response::refused("path_refused", message));
        }
        if request.id == "plan.run"
            && let Some(raw_allow) = request.params.get("allow_paths")
            && !raw_allow.is_null()
        {
            match parse_allow_paths(raw_allow)
                .and_then(|requested| intersect_allow_paths(&request.allow_paths, &requested))
            {
                Ok(_) => {}
                Err(message) => {
                    return Decision::Refuse(Response::refused("path_refused", message));
                }
            }
        }

        // A caller that planned against a revision does not get to straddle someone's edit.
        if let Some(expected) = request.if_revision
            && expected != session.revision()
        {
            return Decision::Refuse(Response::refused(
                "stale_revision",
                format!(
                    "this call was planned against revision {expected} and the document is at {}; \
                     nothing was applied",
                    session.revision()
                ),
            ));
        }

        if let Ok(mut state) = self.state.lock() {
            state.current = Some(request.id.clone());
        }
        Decision::Apply
    }

    /// Build the effective JSON parameters passed into the registry for `request`.
    ///
    /// For `plan.run`, when the plan omits `allow_paths` (or passes `null` / `[]`) while the
    /// caller's `Request.allow_paths` is non-empty, inherit the caller's validated ceiling so
    /// file-touching steps inside the plan can run without widening past `request.allow_paths`.
    pub fn effective_params(request: &Request) -> serde_json::Value {
        let mut params = request.params.clone();
        if request.id == "plan.run"
            && !request.allow_paths.is_empty()
            && let Some(map) = params.as_object_mut()
        {
            let should_inherit = match map.get("allow_paths") {
                None | Some(serde_json::Value::Null) => true,
                Some(serde_json::Value::Array(items)) => items.is_empty(),
                _ => false,
            };
            if should_inherit {
                let inherited: Vec<serde_json::Value> = request
                    .allow_paths
                    .iter()
                    .map(|p| serde_json::Value::String(p.display().to_string()))
                    .collect();
                map.insert(
                    "allow_paths".to_owned(),
                    serde_json::Value::Array(inherited),
                );
            }
        }
        params
    }

    /// Answer one request with a session of this process's own, checks and all.
    pub fn answer(
        &mut self,
        session: &mut Session,
        registry: &Registry,
        ui: UiSnapshot,
        request: Request,
    ) -> Response {
        let before = session.revision();
        let started = Instant::now();
        let response = match self.begin(session, registry, &request) {
            Decision::Refuse(response) => response,
            Decision::Apply => {
                let effective = Self::effective_params(&request);
                match registry.call(&request.id, effective, session, &ui) {
                    Ok(outcome) => Response::ok(outcome.result),
                    Err(error) => Response::error(error.to_json_with_remediation(
                        registry,
                        session,
                        &request.id,
                        &request.params,
                    )),
                }
            }
        };
        self.finish(session, &request, before, started, response)
    }

    /// Record what happened and answer.
    pub fn finish(
        &mut self,
        session: &Session,
        request: &Request,
        before: u64,
        started: Instant,
        response: Response,
    ) -> Response {
        let after = session.revision();
        let sequence = self.calls + 1;
        self.calls = sequence;
        let kind = response
            .error
            .as_ref()
            .and_then(|error| error.get("kind"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let message = if response.ok {
            None
        } else {
            response
                .error
                .as_ref()
                .and_then(|error| error.get("message"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        };
        let target = journal::target_of(&request.params);
        let created = if response.ok && target.is_none() && !request.id.starts_with("doc.export_") {
            journal::created_of(response.result.as_ref())
        } else {
            None
        };
        self.journal.record(Entry {
            sequence,
            command: request.id.clone(),
            target,
            created,
            digest: journal::digest(&request.params),
            ok: response.ok,
            mutated: after > before,
            kind,
            message,
            elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
            revision_before: before,
            revision_after: after,
        });
        if let Ok(mut state) = self.state.lock() {
            state.calls = self.calls;
            state.current = None;
            state.journal = self.journal();
        }
        response
    }
}

/// What the checks said about a request.
pub enum Decision {
    /// Nothing refused it: run the command.
    Apply,
    /// Do not run it, and answer with this.
    Refuse(Response),
}

/// A session, its registry, and what the channel has carried.
pub struct Host {
    registry: Registry,
    session: Session,
    core: AgentCore,
}

impl Default for Host {
    fn default() -> Self {
        Self::new()
    }
}

impl Host {
    /// A host with its own empty document: the headless mode, and every test.
    pub fn new() -> Self {
        Self {
            registry: Registry::new(crate::session::builtin()),
            session: Session::new(),
            core: AgentCore::new(),
        }
    }

    /// A host around a session someone else owns — the window's own.
    pub fn with_session(session: Session) -> Self {
        Self {
            session,
            ..Self::new()
        }
    }

    pub fn core(&mut self) -> &mut AgentCore {
        &mut self.core
    }

    pub fn state(&self) -> Arc<Mutex<AgentState>> {
        self.core.state()
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    pub fn call(&mut self, request: Request) -> Response {
        let ui = self.snapshot();
        self.core
            .answer(&mut self.session, &self.registry, ui, request)
    }

    /// Observe a read-only registry command without recording a journal entry.
    pub fn observe(&mut self, id: &str, params: serde_json::Value) -> Response {
        let ui = self.snapshot();
        match self.registry.call(id, params, &mut self.session, &ui) {
            Ok(outcome) => Response::ok(outcome.result),
            Err(error) => Response::error(error.to_json()),
        }
    }

    /// Journal entries in chronological order (oldest first, ascending `sequence`).
    pub fn journal_chronological(&self) -> Vec<Entry> {
        let mut entries = self.core.journal();
        entries.reverse();
        entries
    }

    /// Monotonic total call sequence recorded by the journal (advances past ring capacity).
    pub fn journal_sequence(&self) -> u64 {
        self.core.calls
    }

    /// What a command sees of the interface. A headless host has no window, so this says so and
    /// carries the channel's own state, which is what `agent.status` reads.
    fn snapshot(&self) -> UiSnapshot {
        let agent = self
            .state()
            .lock()
            .map(|state| state.clone())
            .unwrap_or_default();
        UiSnapshot {
            agent,
            capture: Some(crate::gpu::capture),
            capture_instanced: Some(crate::gpu::capture_instanced),
            grid: self.session.view().grid(),
            display: self.session.view().display(),
            ..UiSnapshot::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A command is named while it runs, and the name is cleared when it ends — which is what the
    /// status bar shows, and it is visible only because the state is set before the command runs.
    #[test]
    fn a_running_command_is_named_and_then_cleared() {
        let mut host = Host::new();
        let mut session = Session::new();
        let registry = Registry::new(crate::session::builtin());
        let request = Request {
            id: "doc.create_body".to_owned(),
            params: json!({}),
            token: String::new(),
            if_revision: None,
            allow_paths: Vec::new(),
        };
        let decision = host.core().begin(&mut session, &registry, &request);
        assert!(matches!(decision, Decision::Apply));
        assert_eq!(
            host.state().lock().expect("state").current.as_deref(),
            Some("doc.create_body")
        );

        let response = host.core().finish(
            &session,
            &request,
            session.revision(),
            crate::time::Instant::now(),
            Response::ok(json!({})),
        );
        assert!(response.ok);
        assert_eq!(host.state().lock().expect("state").current, None);
    }
}
