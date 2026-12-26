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

    /// Narrow an outer/server `allow_paths` ceiling against a caller's requested `allow_paths`.
    ///
    /// Every requested path must be absolute and canonicalize inside at least one ceiling folder.
    /// Any widening, relative path, symlink escape, or non-empty request against an empty ceiling
    /// fails closed with an error.
    pub fn intersect_allow_paths(
        ceiling: &[PathBuf],
        requested: &[PathBuf],
    ) -> Result<Vec<PathBuf>, String> {
        intersect_allow_paths(ceiling, requested)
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

/// Resolve server-configured `allow_paths` ceiling entries to canonical absolute paths.
///
/// Relative server flags (such as `--allow .`) are anchored to the server's working directory
/// before canonicalization so generated plans carry absolute paths while client-supplied
/// relative `allow_paths` remain rejected.
pub fn normalize_ceiling(ceiling: &[PathBuf]) -> Vec<PathBuf> {
    ceiling
        .iter()
        .map(|folder| {
            if folder.is_absolute() {
                real(folder)
            } else if let Ok(cwd) = std::env::current_dir() {
                real(&cwd.join(folder))
            } else {
                real(folder)
            }
        })
        .collect()
}

/// Narrow an outer/server `allow_paths` ceiling against a caller's requested `allow_paths`.
///
/// Per-call or nested `allow_paths` may only narrow the ceiling — never replace or widen it.
/// Every requested path must be absolute and resolve (following symlinks) inside
/// at least one folder in `ceiling`. Any escape, relative path, or non-empty request when
/// `ceiling` is empty fails closed.
pub fn intersect_allow_paths(
    ceiling: &[PathBuf],
    requested: &[PathBuf],
) -> Result<Vec<PathBuf>, String> {
    if requested.is_empty() {
        return Ok(Vec::new());
    }
    if ceiling.is_empty() {
        return Err("requested `allow_paths` cannot widen an empty allow_paths ceiling".to_owned());
    }
    let resolved_ceiling = normalize_ceiling(ceiling);
    let mut narrowed = Vec::with_capacity(requested.len());
    for req in requested {
        if !req.is_absolute() {
            return Err(format!(
                "requested `allow_paths` entry `{}` is a relative path; only absolute paths \
                 inside the allowed ceiling are permitted",
                req.display()
            ));
        }
        let resolved = real(req);
        let inside = resolved_ceiling
            .iter()
            .any(|folder| resolved == *folder || resolved.starts_with(folder));
        if !inside {
            return Err(format!(
                "requested `allow_paths` entry `{}` is outside the allowed ceiling ({})",
                req.display(),
                resolved_ceiling
                    .iter()
                    .map(|folder| folder.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        narrowed.push(resolved);
    }
    Ok(narrowed)
}

/// Parse a JSON `allow_paths` array fail-closed (rejects non-arrays and non-string entries).
pub fn parse_allow_paths(value: &Value) -> Result<Vec<PathBuf>, String> {
    let Some(items) = value.as_array() else {
        return Err("`allow_paths` must be an array of absolute directory paths".to_owned());
    };
    let mut paths = Vec::with_capacity(items.len());
    for item in items {
        let Some(text) = item.as_str() else {
            return Err("every entry in `allow_paths` must be a string path".to_owned());
        };
        if text.is_empty() {
            return Err("`allow_paths` entries must not be empty".to_owned());
        }
        paths.push(PathBuf::from(text));
    }
    Ok(paths)
}

/// Narrow an optional JSON `allow_paths` argument against a server ceiling.
///
/// When `requested` is `None`, the ceiling is inherited unchanged. When `Some(value)`, the
/// requested array is parsed fail-closed and intersected with `ceiling`.
pub fn narrow_optional_allow_paths(
    ceiling: &[PathBuf],
    requested: Option<&Value>,
) -> Result<Vec<PathBuf>, String> {
    match requested {
        None => Ok(normalize_ceiling(ceiling)),
        Some(value) => {
            let parsed = parse_allow_paths(value)?;
            intersect_allow_paths(ceiling, &parsed)
        }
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

    #[test]
    fn intersect_allow_paths_narrows_and_fails_closed_on_widening_or_escape() {
        let base = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("cadio-intersect-test-{}", std::process::id()));
        let allowed = base.join("allowed");
        let sub = allowed.join("sub");
        let sibling = base.join("allowed_sibling");
        let outside = base.join("outside");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&sibling).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        // Narrowing to a subdirectory or equal folder succeeds.
        let narrowed =
            intersect_allow_paths(std::slice::from_ref(&allowed), std::slice::from_ref(&sub))
                .expect("subdir inside ceiling");
        assert_eq!(narrowed, vec![real(&sub)]);
        assert_eq!(
            intersect_allow_paths(std::slice::from_ref(&allowed), &[]).expect("empty request"),
            Vec::<PathBuf>::new()
        );

        // Empty ceiling rejects any non-empty request.
        assert!(intersect_allow_paths(&[], std::slice::from_ref(&sub)).is_err());
        assert_eq!(
            intersect_allow_paths(&[], &[]).expect("both empty"),
            Vec::<PathBuf>::new()
        );

        // Widening to `/`, `/etc`, parent, sibling prefix collision, or relative path is rejected.
        for escaped in [
            PathBuf::from("/"),
            PathBuf::from("/etc"),
            base.clone(),
            sibling.clone(),
            outside.clone(),
            PathBuf::from("../outside"),
            allowed.join("..").join("outside"),
        ] {
            assert!(
                intersect_allow_paths(
                    std::slice::from_ref(&allowed),
                    std::slice::from_ref(&escaped),
                )
                .is_err(),
                "expected `{}` to be rejected against `{}`",
                escaped.display(),
                allowed.display()
            );
        }

        // Symlink inside allowed pointing outside is rejected.
        #[cfg(unix)]
        {
            let link = allowed.join("escape_link");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(
                intersect_allow_paths(std::slice::from_ref(&allowed), &[link]).is_err(),
                "symlink escape must be rejected"
            );
        }

        // Cross-platform traversal and drive-relative confinement checks (essential on Windows).
        let policy = Policy::new(vec![allowed.clone()]);
        let traversal = allowed
            .join("sub")
            .join("..")
            .join("..")
            .join("outside")
            .join("out.cadio");
        assert!(
            policy
                .check_paths(vec![traversal.display().to_string()])
                .is_err(),
            "parent-dir traversal escaping allowed root must be refused"
        );
        assert!(
            policy
                .check_paths(vec![outside.join("escaped.cadio").display().to_string()])
                .is_err(),
            "outside-root absolute path must be refused"
        );
        #[cfg(windows)]
        {
            for drive_relative in ["\\Windows\\System32\\evil.cadio", "C:relative.cadio"] {
                assert!(
                    policy.check_paths(vec![drive_relative.to_owned()]).is_err(),
                    "drive-relative path `{drive_relative}` must be refused on Windows"
                );
            }
        }
        assert!(
            policy
                .check_paths(vec![sub.join("ok.cadio").display().to_string()])
                .is_ok(),
            "path inside allowed root must succeed"
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
