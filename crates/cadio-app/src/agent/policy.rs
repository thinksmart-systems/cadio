//! Which folders a call may touch, and which commands that constrains.
//!
//! The rule is not "the client is trusted": a call states the folders it may use, and a command that
//! names a file resolves inside them or does not run.
//!
//! Which parameters *are* file paths is declared, not guessed: a parameter the schema marks
//! `"format": "path"` is a path, and nothing else is. Inferring it from the name looked tidy and was
//! wrong within a day — `doc.sweep` carries a geometric `path`, and a name-based rule tried to confine
//! a polyline to a folder. A test compares the set this derives with a reviewed list, so a new file
//! command cannot arrive unscoped and silent.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use crate::session::Registry;

/// The property names a command's schema marks as file paths, at any depth.
pub fn path_properties(schema: &Value) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    collect(schema, &mut names);
    names
}

fn collect(schema: &Value, names: &mut BTreeSet<String>) {
    let Value::Object(map) = schema else {
        if let Value::Array(items) = schema {
            for item in items {
                collect(item, names);
            }
        }
        return;
    };
    if let Some(Value::Object(properties)) = map.get("properties") {
        for (name, inner) in properties {
            if inner.get("format").and_then(Value::as_str) == Some("path") {
                names.insert(name.clone());
            }
            collect(inner, names);
        }
    }
    for key in ["items", "additionalProperties", "anyOf", "oneOf", "allOf"] {
        if let Some(inner) = map.get(key) {
            collect(inner, names);
        }
    }
}

/// The commands whose parameter schema marks a path.
pub fn scoped_commands(registry: &Registry) -> BTreeSet<String> {
    registry
        .commands()
        .iter()
        .filter(|command| !path_properties(&command.params_schema()).is_empty())
        .map(|command| command.id.to_owned())
        .collect()
}

/// Every value under a path-marked key, however deep it sits.
pub fn path_values(params: &Value, names: &BTreeSet<String>) -> Vec<String> {
    let mut found = Vec::new();
    walk(params, names, &mut found);
    found
}

fn walk(value: &Value, names: &BTreeSet<String>, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                if names.contains(key)
                    && let Some(text) = inner.as_str()
                {
                    found.push(text.to_owned());
                }
                walk(inner, names, found);
            }
        }
        Value::Array(items) => {
            for item in items {
                walk(item, names, found);
            }
        }
        _ => {}
    }
}

/// The folders one call may use.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Policy {
    pub allowed: Vec<PathBuf>,
}

impl Policy {
    pub fn new(allowed: Vec<PathBuf>) -> Self {
        Self {
            allowed: allowed.into_iter().map(|path| real(&path)).collect(),
        }
    }

    /// Every path this call names must resolve inside the allowed folders.
    ///
    /// A relative path is refused rather than resolved: the channel's working directory is not the
    /// client's, and a check against the wrong one is worse than no check.
    pub fn check(&self, schema: &Value, params: &Value) -> Result<(), String> {
        let names = path_properties(schema);
        self.check_paths(path_values(params, &names))
    }

    /// A save may derive its destination from the session, and source undo restores files from its history.
    pub(crate) fn check_command(
        &self,
        schema: &Value,
        params: &Value,
        id: &str,
        session: &crate::session::Session,
    ) -> Result<(), String> {
        self.check(schema, params)?;
        if id == "doc.save" && params["path"].is_null() {
            self.check_paths(vec![crate::session::program::save_destination(
                session, None,
            )])?;
        }
        if matches!(id, "edit.undo" | "design.undo") {
            self.check_paths(
                session
                    .design_undo_paths()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect(),
            )?;
        }
        Ok(())
    }

    pub fn check_paths(&self, paths: Vec<String>) -> Result<(), String> {
        if paths.is_empty() {
            return Ok(());
        }
        if self.allowed.is_empty() {
            return Err(
                "this call names a file but states no `allow_paths`: a file command on the channel \
                 must say which folders it may use"
                    .to_owned(),
            );
        }
        for text in paths {
            let path = Path::new(&text);
            if !path.is_absolute() {
                return Err(format!(
                    "`{text}` is a relative path: the channel takes absolute paths, because its \
                     working directory is not the caller's"
                ));
            }
            let resolved = real(path);
            let inside = self
                .allowed
                .iter()
                .any(|folder| resolved == *folder || resolved.starts_with(folder));
            if !inside {
                return Err(format!(
                    "`{text}` is outside the folders this call allowed ({}); nothing was written",
                    self.allowed
                        .iter()
                        .map(|folder| folder.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
        Ok(())
    }
}

/// What a path really is: the deepest ancestor that exists, canonicalised — so every symlink on the
/// way is followed — with the still-missing tail appended.
///
/// Lexical normalisation is **not** enough, and the comment that said a symlink could not talk its way
/// out was wrong: `allowed/escape -> /elsewhere` passes a prefix test and writes to `/elsewhere`. Only
/// the filesystem can answer where a path lands, so a path is checked where it lands.
fn real(path: &Path) -> PathBuf {
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut candidate = path.to_path_buf();
    loop {
        if let Ok(resolved) = std::fs::canonicalize(&candidate) {
            let mut out = resolved;
            for part in tail.iter().rev() {
                out.push(part);
            }
            return out;
        }
        let Some(name) = candidate.file_name().map(|name| name.to_os_string()) else {
            return normalize(path);
        };
        tail.push(name);
        match candidate.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => candidate = parent.to_path_buf(),
            // A path with nothing existing above it is compared as written.
            _ => return normalize(path),
        }
    }
}

/// Resolve `.` and `..` lexically. A fallback for a path with no existing ancestor.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(Component::ParentDir);
                }
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod source_undo {
    use super::*;
    use crate::session::Session;
    #[test]
    fn a_save_with_no_explicit_path_checks_the_existing_destination() {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let dest = root.join("cadio-agent-save-test.cadio");
        let mut session = Session::new();
        session.set_path(Some(dest.to_string_lossy().into_owned()));
        let p = serde_json::json!({});
        assert!(
            Policy::new(vec![])
                .check_command(&Value::Null, &p, "doc.save", &session)
                .is_err()
        );
        assert!(
            Policy::new(vec![root])
                .check_command(&Value::Null, &p, "doc.save", &session)
                .is_ok()
        );
    }
    #[test]
    fn the_allowed_directories_must_cover_every_file_of_an_undo() {
        let root = std::env::temp_dir().canonicalize().unwrap();
        let held = root.join("cadio-undo-permitted");
        let other = root.join("cadio-undo-other");
        let mut session = Session::new();
        session.push_design_undo_files(vec![
            (held.join("lib.rs"), String::new()),
            (other.join("Cadio.toml"), String::new()),
        ]);
        let allowed = Policy::new(vec![held]);
        for id in ["edit.undo", "design.undo"] {
            assert!(
                allowed
                    .check_command(&Value::Null, &Value::Null, id, &session)
                    .is_err()
            );
        }
        let all = Policy::new(vec![root]);
        assert!(
            all.check_command(&Value::Null, &Value::Null, "edit.undo", &session)
                .is_ok()
        );
        assert!(session.has_design_undo());
    }
}
