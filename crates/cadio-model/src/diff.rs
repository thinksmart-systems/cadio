//! What changed between two versions of the same document.
//!
//! A diff compares by identity, not by position: a record is the same command when its
//! `id` is the same, whatever moved around it. Parameter names are visited in sorted order
//! so two runs of the same comparison print the same answer.

use crate::document::{Document, Record, Unit};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Two documents that cannot be compared at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffError {
    /// Comparing across units would need a conversion the diff must not invent.
    UnitsDiffer { before: Unit, after: Unit },
}

impl fmt::Display for DiffError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DiffError::UnitsDiffer { before, after } => write!(
                formatter,
                "the versions are in different units ({} and {}), so their numbers are not comparable",
                before.as_str(),
                after.as_str()
            ),
        }
    }
}

impl std::error::Error for DiffError {}

/// One value that differs, named by the record and the parameter that holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct ParameterChange {
    pub id: String,
    pub command: String,
    /// A parameter name, or `command` when the record names a different command, or
    /// `resolved.<key>` when a selection resolved to different entities.
    pub parameter: String,
    /// `None` when the parameter is new in the later version.
    pub before: Option<Value>,
    /// `None` when the parameter is gone in the later version.
    pub after: Option<Value>,
}

/// The difference between two documents, by identity.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DocumentDiff {
    /// Record ids present only in the later version, in id order.
    pub added: Vec<String>,
    /// Record ids present only in the earlier version, in id order.
    pub removed: Vec<String>,
    /// Input changes followed by record changes in id order then parameter order.
    pub changed: Vec<ParameterChange>,
    /// Set when the document's own unit changed, which is not a record difference.
    pub units: Option<(Unit, Unit)>,
}

impl DocumentDiff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.removed.is_empty()
            && self.changed.is_empty()
            && self.units.is_none()
    }
}

/// Compare two versions of a document by record identity.
pub fn diff(before: &Document, after: &Document) -> Result<DocumentDiff, DiffError> {
    if before.units != after.units {
        return Err(DiffError::UnitsDiffer {
            before: before.units,
            after: after.units,
        });
    }

    fn index(doc: &Document) -> BTreeMap<&str, &Record> {
        doc.program
            .iter()
            .map(|record| (record.id.as_str(), record))
            .collect()
    }
    let earlier = index(before);
    let later = index(after);
    // Compare relative order among surviving statements. Insertions and
    // deletions alone do not move their unchanged neighbours.
    fn preceding<'a>(
        doc: &'a Document,
        other: &BTreeMap<&str, &Record>,
    ) -> BTreeMap<&'a str, Option<&'a str>> {
        let mut previous = None;
        doc.program
            .iter()
            .map(|r| r.id.as_str())
            .filter(|id| other.contains_key(id))
            .map(|id| (id, previous.replace(id)))
            .collect()
    }
    let old_order = preceding(before, &later);
    let new_order = preceding(after, &earlier);
    let mut result = DocumentDiff {
        changed: input_changes(before, after),
        ..Default::default()
    };
    for (&id, record) in &later {
        if let Some(old) = earlier.get(id) {
            changes_of(old, record, &mut result.changed);
            if old_order[id] != new_order[id] {
                result.changed.push(ParameterChange {
                    id: id.to_owned(),
                    command: record.command.clone(),
                    parameter: "program.after".into(),
                    before: Some(json!(old_order[id])),
                    after: Some(json!(new_order[id])),
                });
            }
        } else {
            result.added.push(id.to_owned());
        }
    }
    result.removed = earlier
        .into_keys()
        .filter(|id| !later.contains_key(id))
        .map(str::to_owned)
        .collect();
    Ok(result)
}

/// Compare authored inputs even when the displayed geometry is unchanged.
/// Header identifiers contain a space, so they cannot collide with record IDs.
pub fn input_changes(before: &Document, after: &Document) -> Vec<ParameterChange> {
    let mut changes = Vec::new();
    let mut add =
        |id: &str, command: &str, parameter: &str, old: Option<Value>, new: Option<Value>| {
            if old != new {
                changes.push(ParameterChange {
                    id: id.into(),
                    command: command.into(),
                    parameter: parameter.into(),
                    before: old,
                    after: new,
                });
            }
        };
    for (id, command, a, b) in [
        (
            "! param",
            "doc.set_parameter",
            &before.parameters,
            &after.parameters,
        ),
        (
            "! bind",
            "doc.bind_parameter",
            &before.bindings,
            &after.bindings,
        ),
    ] {
        for key in keys(a, b) {
            add(
                id,
                command,
                key,
                a.get(key).cloned().map(Value::String),
                b.get(key).cloned().map(Value::String),
            );
        }
    }
    for name in keys(&before.configurations, &after.configurations) {
        let id = format!("! config {name}");
        let command = crate::commands::SET_CONFIGURATION;
        match (
            before.configurations.get(name),
            after.configurations.get(name),
        ) {
            (Some(a), Some(b)) => {
                add(
                    &id,
                    command,
                    "description",
                    a.description.clone().map(Value::String),
                    b.description.clone().map(Value::String),
                );
                for key in keys(&a.parameters, &b.parameters) {
                    add(
                        &id,
                        command,
                        &format!("parameters.{key}"),
                        a.parameters.get(key).copied().map(Value::from),
                        b.parameters.get(key).copied().map(Value::from),
                    );
                }
            }
            (a, b) => {
                let row = |c: &crate::Configuration| json!({"description":c.description,"parameters":c.parameters});
                add(
                    &id,
                    if b.is_some() {
                        command
                    } else {
                        crate::commands::REMOVE_CONFIGURATION
                    },
                    "row",
                    a.map(row),
                    b.map(row),
                );
            }
        }
    }
    add(
        "! active_config",
        crate::commands::ACTIVATE_CONFIGURATION,
        "name",
        before.active_configuration.clone().map(Value::String),
        after.active_configuration.clone().map(Value::String),
    );
    fn sources(doc: &Document) -> BTreeMap<String, &crate::ExternalLink> {
        doc.links
            .iter()
            .map(|link| (link.definition.clone(), &link.source))
            .collect()
    }
    let (a, b) = (sources(before), sources(after));
    for name in keys(&a, &b) {
        add(
            &format!("! link {name}"),
            "doc.link_component",
            "source",
            a.get(name).map(|s| json!(s)),
            b.get(name).map(|s| json!(s)),
        );
    }
    changes
}

fn keys<'a, T>(a: &'a BTreeMap<String, T>, b: &'a BTreeMap<String, T>) -> BTreeSet<&'a String> {
    a.keys().chain(b.keys()).collect()
}

/// Compare one record with its earlier self.
fn changes_of(old: &Record, new: &Record, changes: &mut Vec<ParameterChange>) {
    if old.command != new.command {
        changes.push(ParameterChange {
            id: new.id.clone(),
            command: new.command.clone(),
            parameter: "command".to_owned(),
            before: Some(Value::String(old.command.clone())),
            after: Some(Value::String(new.command.clone())),
        });
    }

    if old.params.is_object() && new.params.is_object() {
        for name in parameter_names(&old.params, &new.params) {
            let before = old.params.get(&name).cloned();
            let after = new.params.get(&name).cloned();
            if before != after {
                changes.push(ParameterChange {
                    id: new.id.clone(),
                    command: new.command.clone(),
                    parameter: name,
                    before,
                    after,
                });
            }
        }
    } else if old.params != new.params {
        // A command whose parameters are not an object has one value, not names.
        changes.push(ParameterChange {
            id: new.id.clone(),
            command: new.command.clone(),
            parameter: "params".to_owned(),
            before: Some(old.params.clone()),
            after: Some(new.params.clone()),
        });
    }

    for key in old
        .resolved
        .keys()
        .chain(new.resolved.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let before = old.resolved.get(key);
        let after = new.resolved.get(key);
        if before != after {
            changes.push(ParameterChange {
                id: new.id.clone(),
                command: new.command.clone(),
                parameter: format!("resolved.{key}"),
                before: before.map(|ids| {
                    Value::Array(ids.iter().cloned().map(Value::String).collect::<Vec<_>>())
                }),
                after: after.map(|ids| {
                    Value::Array(ids.iter().cloned().map(Value::String).collect::<Vec<_>>())
                }),
            });
        }
    }
}

/// Every parameter name either version mentions, in sorted order.
fn parameter_names(before: &Value, after: &Value) -> Vec<String> {
    let mut names: Vec<String> = before
        .as_object()
        .into_iter()
        .flat_map(|object| object.keys().cloned())
        .chain(
            after
                .as_object()
                .into_iter()
                .flat_map(|object| object.keys().cloned()),
        )
        .collect();
    names.sort();
    names.dedup();
    names
}
