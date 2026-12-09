//! The headless entry point: the same registry, the same commands, no window.
//!
//! A caller sends one JSON request and gets one JSON response. Every answer is
//! either a result or a described error; nothing panics and nothing is silently
//! dropped. The window's `Shell::call` and this driver reach commands through
//! the same `Registry::call`, so what a script can do is what a person can do.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::command::{CallOutcome, CommandError, ParamCheck, Registry};
use super::{Session, UiSnapshot, builtin};

/// One request from an agent: a command id and its parameters.
#[derive(Clone, Debug, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub id: String,
    /// Parameters as the command's schema describes them. Absent means none.
    #[serde(default)]
    pub params: Value,
}

/// A session, a registry and an empty interface, which is all a command needs
/// to run without a window.
pub struct Driver {
    registry: Registry,
    session: Session,
    ui: UiSnapshot,
}

impl Default for Driver {
    fn default() -> Self {
        Self::new()
    }
}

impl Driver {
    pub fn new() -> Self {
        Self::with_check(ParamCheck::Strict)
    }

    /// The window runs in advisory mode so a person is warned and not blocked;
    /// a driver is strict, because a caller can fix its own parameters and a
    /// silently ignored one is a wrong result.
    pub fn with_check(mode: ParamCheck) -> Self {
        Self {
            registry: Registry::new(builtin()).with_mode(mode),
            session: Session::new(),
            ui: UiSnapshot::default(),
        }
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The session, for a caller that needs to set something the commands do not
    /// carry — a test naming a document, or a host restoring state on startup.
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// Run a command. The caller gets the result, or a described failure.
    pub fn call(&mut self, id: &str, params: Value) -> Result<CallOutcome, CommandError> {
        self.registry.call(id, params, &mut self.session, &self.ui)
    }

    /// Answer one JSON request with one JSON response.
    ///
    /// The shape is the whole protocol: `{"id": "...", "params": {...}}` in,
    /// `{"ok": true, "result": ...}` or `{"ok": false, "error": {...}}` out.
    pub fn request(&mut self, request: &str) -> String {
        let parsed: Result<Request, _> = serde_json::from_str(request);
        let response = match parsed {
            Ok(request) => {
                let id = request.id.clone();
                match self.call(&id, request.params) {
                    Ok(outcome) => json!({
                        "ok": true,
                        "id": id,
                        "result": outcome.result,
                        "warnings": outcome.warnings,
                    }),
                    Err(error) => failed(&id, &error),
                }
            }
            Err(error) => json!({
                "ok": false,
                "error": {
                    "kind": "invalid_request",
                    "message": error.to_string(),
                },
            }),
        };
        response.to_string()
    }
}

/// The error half of the protocol, so a failure reads the same everywhere.
pub fn failed(id: &str, error: &CommandError) -> Value {
    let described = error.to_json();
    json!({
        "ok": false,
        "id": id,
        "error": {
            "kind": described["kind"],
            "message": described["message"],
        },
    })
}
