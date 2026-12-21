//! One command surface for people, tests and agents.
//!
//! Every registered command declares its parameter and result types, so its JSON
//! schema is derived rather than written. See
//! `docs/adr/0003-agent-native-command-surface.md`.

use schemars::{JsonSchema, schema_for};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use super::{Session, UiSnapshot};

/// Where a command belongs in the interface. Not a rendering instruction: the
/// command bar, the palette and the driver all read the same value.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Document,
    /// Editing an existing document: the dress-up and housekeeping commands.
    Modify,
    /// Where the camera stands.
    Orient,
    /// How the sheet presents the model.
    Display,
    View,
    System,
    Observe,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Group::Document => "Document",
            Group::Modify => "Modify",
            Group::Orient => "Orient",
            Group::Display => "Display",
            Group::View => "View",
            Group::System => "System",
            Group::Observe => "Observe",
        }
    }
}

/// Everything a command may touch. Interface state is read-only on purpose: a
/// command may observe the interface, never drive it.
pub struct CallCtx<'a> {
    pub session: &'a mut Session,
    pub ui: &'a UiSnapshot,
    pub registry: &'a Registry,
    /// A successful check that found no changes must leave history untouched.
    pub(super) unchanged: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ParamCheck {
    #[default]
    Off,
    Advisory,
    Strict,
}

#[derive(Clone, Debug, Default)]
pub struct CallOutcome {
    pub result: Value,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandError {
    UnknownCommand(String),
    InvalidParams(String),
    UnknownParameter {
        key: String,
        suggestion: Option<String>,
    },
    Unsupported(String),
    Refused(String),
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CommandError::UnknownCommand(id) => write!(f, "unknown command `{id}`"),
            CommandError::InvalidParams(message) => write!(f, "invalid parameters: {message}"),
            CommandError::UnknownParameter {
                key,
                suggestion: Some(suggestion),
            } => {
                write!(f, "unknown parameter `{key}`; did you mean `{suggestion}`?")
            }
            CommandError::UnknownParameter {
                key,
                suggestion: None,
            } => {
                write!(f, "unknown parameter `{key}`")
            }
            // The reason stands alone: every surface that shows an error already
            // says which kind it is, and "refused: refused:" reads like a bug.
            CommandError::Unsupported(reason) | CommandError::Refused(reason) => {
                write!(f, "{reason}")
            }
        }
    }
}

impl std::error::Error for CommandError {}

fn is_unsupported_reason(reason: &str) -> bool {
    reason.starts_with("unsupported capability `")
}

impl CommandError {
    /// The machine-readable form every transport reports.
    pub fn to_json(&self) -> Value {
        let (kind, message) = match self {
            CommandError::UnknownCommand(_) => ("unknown_command", self.to_string()),
            CommandError::InvalidParams(_) => ("invalid_params", self.to_string()),
            CommandError::UnknownParameter { .. } => ("unknown_parameter", self.to_string()),
            CommandError::Unsupported(_) => ("unsupported", self.to_string()),
            CommandError::Refused(reason) => (
                if is_unsupported_reason(reason) {
                    "unsupported"
                } else {
                    "refused"
                },
                self.to_string(),
            ),
        };
        let mut obj = Map::new();
        obj.insert("kind".to_owned(), Value::String(kind.to_owned()));
        obj.insert("message".to_owned(), Value::String(message));
        if let CommandError::UnknownParameter {
            suggestion: Some(suggestion),
            ..
        } = self
        {
            obj.insert(
                "remediation".to_owned(),
                serde_json::json!({ "suggested_parameter": suggestion }),
            );
        }
        Value::Object(obj)
    }

    /// Machine-readable error JSON enriched with structured `RefusalCard`
    /// recovery hints (`remediation`) when the failure is a modeling/capability refusal.
    pub fn to_json_with_remediation(
        &self,
        registry: &Registry,
        session: &Session,
        command: &str,
        params: &Value,
    ) -> Value {
        let mut error = self.to_json();
        if let CommandError::Refused(reason) | CommandError::Unsupported(reason) = self {
            let card = crate::refusal::RefusalCard::from_command(
                registry, session, command, params, reason,
            );
            if let Some(remediation) = card.remediation_json(session)
                && let Some(obj) = error.as_object_mut()
            {
                obj.insert("remediation".to_owned(), remediation);
            }
        }
        error
    }
}

/// A command body: JSON parameters in, JSON result out.
type Execute = Box<dyn Fn(&mut CallCtx<'_>, Value, bool) -> Result<Value, CommandError> + 'static>;

/// When a command can run at all. A tile for a command that cannot run is shown
/// disabled rather than as a control that refuses, and `system.press` says why.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Requirement {
    /// Always available.
    #[default]
    Always,
    /// Only while a feature is being built.
    Pending,
    /// Only when there is something to undo.
    Undo,
    /// Only when there is something to redo.
    Redo,
    /// Only when the document holds a feature.
    Document,
}

/// A way to run a command with one parameter already decided, so a ribbon can
/// offer the same command as several tiles ("Shaded", "Wireframe") without
/// three commands that mean one thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub label: &'static str,
    pub key: &'static str,
    pub value: &'static str,
}

impl Preset {
    /// The parameters this tile runs with.
    pub fn params(&self) -> Value {
        serde_json::json!({ self.key: self.value })
    }
}

/// A registered command. Constructed through [`command`], so the schemas always
/// come from the parameter and result types.
pub struct Command {
    pub id: &'static str,
    pub label: &'static str,
    /// Short label for a dense ribbon tile; the full label stays for the
    /// palette, the command list and tooltips.
    pub short: &'static str,
    pub group: Group,
    pub shortcut: Option<&'static str>,
    /// What has to be true for the command to run.
    pub requirement: Requirement,
    /// Whether the command belongs on a ribbon tile. Pointer affordances such
    /// as a hover do not: a tile is something a person can choose to do.
    pub on_tile: bool,
    /// The ways this command can be run from a ribbon, each a tile. Empty for a
    /// command that takes no parameters worth choosing.
    pub presets: Vec<Preset>,
    /// A parameter a tile fills from the selection, so "Delete" is a tile that
    /// deletes what is picked instead of a tile that cannot run.
    pub selection_param: Option<&'static str>,
    /// Whether the command reads the **whole** selection rather than one body.
    ///
    /// A command that names one body needs exactly one selected: with two selected it would
    /// have to guess, and guessing is how a "Hole" tile cuts the wrong body. Only a command
    /// that says it takes many may be pressed with several selected.
    pub multi_selection: bool,
    /// Whether running this command is part of the document's authored history.
    ///
    /// Only commands that change the document opt in. Undo, rollback, camera and
    /// selection do not: they replay or view history rather than write it.
    pub records: bool,
    params_schema: fn() -> Value,
    result_schema: fn() -> Value,
    run: Execute,
}

impl Command {
    /// Whether an operator can invoke the command without entering additional parameters.
    pub fn runs_from_selection(&self) -> bool {
        if !self.requires_params() {
            return true;
        }
        let Some(sel_key) = self.selection_param else {
            return false;
        };
        let schema = self.params_schema();
        schema
            .get("required")
            .and_then(Value::as_array)
            .is_some_and(|required| {
                !required.is_empty() && required.iter().all(|item| item.as_str() == Some(sel_key))
            })
    }

    /// Whether the command can run against this session right now.
    pub fn available(&self, session: &super::Session) -> bool {
        self.unavailable_reason(session).is_none()
    }

    /// Why the command cannot run against this session right now, if any.
    pub fn unavailable_reason(&self, session: &super::Session) -> Option<&'static str> {
        self.unavailable_reason_with_params(session, None)
    }

    /// An explicit task target satisfies the selection requirement. The card
    /// still lets the command validate that the named target can be edited.
    pub(crate) fn unavailable_reason_with_params(
        &self,
        session: &super::Session,
        overrides: Option<&Map<String, Value>>,
    ) -> Option<&'static str> {
        // A command that names one body is available only when exactly one is selected: with
        // two selected its tile has no id to send, and falling back to "the last feature" would
        // act on a body nobody picked. A command that reads the whole selection says so.
        if let Some(key) = self.selection_param
            && !overrides
                .and_then(|values| values.get(key))
                .is_some_and(|value| {
                    let names_body =
                        |id: &Value| id.as_str().is_some_and(|id| !id.trim().is_empty());
                    if self.selection_is_array() {
                        value
                            .as_array()
                            .is_some_and(|ids| !ids.is_empty() && ids.iter().all(names_body))
                    } else {
                        names_body(value)
                    }
                })
        {
            let selected = session.selected_feature_ids().len();
            if selected == 0 {
                return Some(if self.multi_selection {
                    "select at least one body"
                } else {
                    "select one body"
                });
            }
            if !self.multi_selection && selected > 1 {
                return Some("select a single body");
            }
        }
        match self.requirement {
            Requirement::Always => None,
            Requirement::Pending if session.pending().is_none() => {
                Some("no feature is being built")
            }
            Requirement::Undo if session.undo_depth() == 0 => Some("nothing to undo"),
            Requirement::Redo if session.redo_depth() == 0 => Some("nothing to redo"),
            Requirement::Document if session.features().is_empty() => Some("add a body first"),
            _ => None,
        }
    }

    /// Whether `selection_param` names an array property in the parameter schema.
    pub fn selection_is_array(&self) -> bool {
        let Some(param) = self.selection_param else {
            return false;
        };
        self.params_schema()
            .get("properties")
            .and_then(|properties| properties.get(param))
            .and_then(|property| property.get("type"))
            .and_then(Value::as_str)
            == Some("array")
    }

    /// Declare what has to be true before this command can run.
    pub fn requiring(mut self, requirement: Requirement) -> Self {
        self.requirement = requirement;
        self
    }

    /// Offer this command as a tile that runs on what the selection addresses.
    pub fn on_selection(mut self, param: &'static str) -> Self {
        self.selection_param = Some(param);
        self
    }

    /// This command reads the whole selection: two bodies for a boolean, a plate and a tool for
    /// a cut. Without it a selection-driven command needs exactly one body selected.
    pub fn accepts_many(mut self) -> Self {
        self.multi_selection = true;
        self
    }

    /// Offer this command as a tile that runs one parameter value.
    pub fn preset(mut self, label: &'static str, key: &'static str, value: &'static str) -> Self {
        self.presets.push(Preset { label, key, value });
        self
    }

    /// Use the same rule when recording a call and validating a saved step.
    /// A drag without a commit only measures a candidate pose.
    pub(super) fn records_call(&self, params: &Value) -> bool {
        self.records && (self.id != cadio_model::commands::DRAG_DOF || params["commit"] == true)
    }

    /// Declare that running this command writes the document's history.
    pub fn recorded(mut self) -> Self {
        self.records = true;
        self
    }

    /// Keep the command out of the ribbon: it is reachable by a pointer or a
    /// caller, but it is not a choice a tile can offer.
    pub fn off_tile(mut self) -> Self {
        self.on_tile = false;
        self
    }

    pub fn params_schema(&self) -> Value {
        (self.params_schema)()
    }

    pub fn result_schema(&self) -> Value {
        (self.result_schema)()
    }

    /// Whether the command cannot run without parameters, and therefore does
    /// not belong on a tile that runs with none.
    pub fn requires_params(&self) -> bool {
        let schema = self.params_schema();
        schema
            .get("required")
            .and_then(Value::as_array)
            .is_some_and(|required| !required.is_empty())
    }

    /// The schema's property names, used for parameter checking.
    pub fn declared_params(&self) -> Vec<String> {
        let schema = self.params_schema();
        schema
            .get("properties")
            .and_then(Value::as_object)
            .map(|properties| properties.keys().cloned().collect())
            .unwrap_or_default()
    }
}

/// Declare a command from its parameter and result types.
pub fn command<P, R>(
    id: &'static str,
    label: &'static str,
    short: &'static str,
    group: Group,
    shortcut: Option<&'static str>,
    run: fn(&mut CallCtx<'_>, P) -> Result<R, CommandError>,
) -> Command
where
    P: DeserializeOwned + JsonSchema + 'static,
    R: Serialize + JsonSchema + 'static,
{
    command_with_reply(
        id,
        label,
        short,
        group,
        shortcut,
        move |ctx, params, reply| {
            let value = run(ctx, params)?;
            Ok(reply.then_some(value))
        },
    )
}

/// Replay runs the same operation but consumes no response. Commands whose
/// response requires measurement can leave that work to an actual caller.
pub(super) fn command_with_reply<P, R>(
    id: &'static str,
    label: &'static str,
    short: &'static str,
    group: Group,
    shortcut: Option<&'static str>,
    run: impl Fn(&mut CallCtx<'_>, P, bool) -> Result<Option<R>, CommandError> + 'static,
) -> Command
where
    P: DeserializeOwned + JsonSchema + 'static,
    R: Serialize + JsonSchema + 'static,
{
    Command {
        id,
        label,
        short,
        group,
        shortcut,
        requirement: Requirement::Always,
        on_tile: true,
        presets: Vec::new(),
        selection_param: None,
        multi_selection: false,
        records: false,
        params_schema: || serde_json::to_value(schema_for!(P)).unwrap_or(Value::Null),
        result_schema: || serde_json::to_value(schema_for!(R)).unwrap_or(Value::Null),
        run: Box::new(move |ctx, params, reply| {
            let params: P = serde_json::from_value(params)
                .map_err(|error| CommandError::InvalidParams(error.to_string()))?;
            let Some(result) = run(ctx, params, reply)? else {
                return Ok(Value::Null);
            };
            serde_json::to_value(result)
                .map_err(|error| CommandError::InvalidParams(error.to_string()))
        }),
    }
}

pub struct Registry {
    commands: Vec<Command>,
    mode: ParamCheck,
}

impl Registry {
    pub fn new(commands: Vec<Command>) -> Self {
        Self {
            commands,
            mode: ParamCheck::Off,
        }
    }

    pub fn with_mode(mut self, mode: ParamCheck) -> Self {
        self.mode = mode;
        self
    }

    pub fn mode(&self) -> ParamCheck {
        self.mode
    }

    pub fn set_mode(&mut self, mode: ParamCheck) {
        self.mode = mode;
    }

    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    pub fn get(&self, id: &str) -> Option<&Command> {
        self.commands.iter().find(|command| command.id == id)
    }

    /// The single dispatch path. The command bar, the palette, the keymap, the
    /// script runner and a remote caller all reach a command through here.
    pub fn call(
        &self,
        id: &str,
        params: Value,
        session: &mut Session,
        ui: &UiSnapshot,
    ) -> Result<CallOutcome, CommandError> {
        self.dispatch(id, params, session, ui, true)
    }

    pub(super) fn replay(
        &self,
        id: &str,
        params: Value,
        session: &mut Session,
        ui: &UiSnapshot,
    ) -> Result<(), CommandError> {
        self.dispatch(id, params, session, ui, false).map(|_| ())
    }

    fn dispatch(
        &self,
        id: &str,
        params: Value,
        session: &mut Session,
        ui: &UiSnapshot,
        reply: bool,
    ) -> Result<CallOutcome, CommandError> {
        let _cmd_span = tracing::debug_span!("cadio.command", id, reply).entered();
        let mut ctx = CallCtx {
            session,
            ui,
            registry: self,
            unchanged: false,
        };
        let command = self
            .get(id)
            .ok_or_else(|| CommandError::UnknownCommand(id.to_owned()))?;

        let mut params = if params.is_null() {
            serde_json::json!({})
        } else {
            params
        };

        let mut warnings = Vec::new();
        if self.mode != ParamCheck::Off {
            let declared = command.declared_params();
            let supplied = params.as_object().cloned().unwrap_or_default();
            let mut unknown = Vec::new();
            for key in supplied.keys() {
                if !declared.iter().any(|declared| declared == key) {
                    unknown.push(key.clone());
                }
            }
            for key in unknown {
                let error = CommandError::UnknownParameter {
                    key: key.clone(),
                    suggestion: closest(&key, &declared),
                };
                if self.mode == ParamCheck::Strict {
                    return Err(error);
                }
                warnings.push(error.to_string());
                if let Some(params) = params.as_object_mut() {
                    params.remove(&key);
                }
            }
        }

        // Which features exist before the call, so a record can say what it made
        // even when the command reports only the feature it returns.
        let result = if ctx.session.recording && command.records_call(&params) {
            let known = ctx.session.feature_ids();
            let result = (command.run)(&mut ctx, params.clone(), true)?;
            if !ctx.unchanged {
                let created = ctx.session.created_since(&known);
                ctx.session.record(command.id, params, &result, created);
            }
            result
        } else {
            (command.run)(&mut ctx, params, reply)?
        };
        Ok(CallOutcome { result, warnings })
    }
}

/// The closest declared key within a small edit distance, for `did you mean`.
fn closest(key: &str, candidates: &[String]) -> Option<String> {
    candidates
        .iter()
        .map(|candidate| (distance(key, candidate), candidate))
        .filter(|(distance, _)| *distance <= 3)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate.clone())
}

fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (row, a_char) in a.iter().enumerate() {
        current[0] = row + 1;
        for (column, b_char) in b.iter().enumerate() {
            let substitution = previous[column] + usize::from(a_char != b_char);
            current[column + 1] = substitution
                .min(previous[column + 1] + 1)
                .min(current[column] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

#[cfg(test)]
mod tests;
