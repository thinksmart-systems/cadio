//! What changed between two versions of the same document.
//!
//! A diff compares by identity, not by position: a record is the same command when its
//! `id` is the same, whatever moved around it. Parameter names are visited in sorted order
//! so two runs of the same comparison print the same answer.

use crate::document::{Document, Record, Unit};
use serde_json::Value;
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
    /// Every value that changed, in id order then parameter order.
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

    let mut result = DocumentDiff::default();

    for record in &after.program {
        if !before.program.iter().any(|old| old.id == record.id) {
            result.added.push(record.id.clone());
        }
    }
    for record in &before.program {
        if !after.program.iter().any(|new| new.id == record.id) {
            result.removed.push(record.id.clone());
        }
    }

    // Walk the later version in id order, so the report is stable.
    let mut later: Vec<&Record> = after.program.iter().collect();
    later.sort_by(|left, right| left.id.cmp(&right.id));
    for record in later {
        if let Some(old) = before.program.iter().find(|old| old.id == record.id) {
            changes_of(old, record, &mut result.changed);
        }
    }

    Ok(result)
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
