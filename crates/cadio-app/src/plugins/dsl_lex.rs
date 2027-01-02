//! Lexical safety audit and line-level top-level declaration tracker for `.rs` DSL packages.

use super::abi::PluginError;

/// Single-pass Rust lexical state tracker across lines for identifying clean top-level
/// `const` declarations while ignoring nested `/* ... */` block comments, multi-line/raw
/// strings, and braced function/module bodies.
#[derive(Default)]
pub(crate) struct RustLineLexState {
    block_comment_depth: usize,
    in_string: bool,
    raw_string_hashes: Option<usize>,
    brace_depth: usize,
}

impl RustLineLexState {
    pub(crate) fn advance_line_is_clean_top_level(&mut self, line: &str) -> bool {
        let starts_clean = self.block_comment_depth == 0
            && !self.in_string
            && self.raw_string_hashes.is_none()
            && self.brace_depth == 0;
        let mut saw_complex = false;
        let bytes = line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if let Some(hashes) = self.raw_string_hashes {
                if bytes[i] == b'"' {
                    let mut h = 0usize;
                    while h < hashes && i + 1 + h < bytes.len() && bytes[i + 1 + h] == b'#' {
                        h += 1;
                    }
                    if h == hashes {
                        self.raw_string_hashes = None;
                        i += 1 + hashes;
                        continue;
                    }
                }
                i += 1;
                continue;
            }
            if self.in_string {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    self.in_string = false;
                }
                i += 1;
                continue;
            }
            if self.block_comment_depth > 0 {
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    self.block_comment_depth += 1;
                    i += 2;
                    continue;
                }
                if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    self.block_comment_depth -= 1;
                    i += 2;
                    continue;
                }
                i += 1;
                continue;
            }
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                break;
            }
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                saw_complex = true;
                self.block_comment_depth = 1;
                i += 2;
                continue;
            }
            let ident_before =
                i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let raw_start = if !ident_before && bytes[i] == b'r' {
                Some(i + 1)
            } else if !ident_before
                && i + 1 < bytes.len()
                && bytes[i] == b'b'
                && bytes[i + 1] == b'r'
            {
                Some(i + 2)
            } else {
                None
            };
            if let Some(mut j) = raw_start {
                let mut hashes = 0usize;
                while j < bytes.len() && bytes[j] == b'#' {
                    hashes += 1;
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'"' {
                    saw_complex = true;
                    self.raw_string_hashes = Some(hashes);
                    i = j + 1;
                    continue;
                }
            }
            if bytes[i] == b'"' {
                saw_complex = true;
                self.in_string = true;
                i += 1;
                continue;
            }
            if bytes[i] == b'\'' {
                if i + 2 < bytes.len() && bytes[i + 1] == b'\\' {
                    let mut j = i + 3;
                    while j < bytes.len() && bytes[j] != b'\'' {
                        j += 1;
                    }
                    if j < bytes.len() {
                        i = j + 1;
                        continue;
                    }
                } else if i + 2 < bytes.len() && bytes[i + 2] == b'\'' {
                    i += 3;
                    continue;
                }
            }
            if bytes[i] == b'{' {
                saw_complex = true;
                self.brace_depth += 1;
            } else if bytes[i] == b'}' {
                saw_complex = true;
                self.brace_depth = self.brace_depth.saturating_sub(1);
            }
            i += 1;
        }
        starts_clean
            && !saw_complex
            && self.block_comment_depth == 0
            && !self.in_string
            && self.raw_string_hashes.is_none()
            && self.brace_depth == 0
    }
}

/// Token-aware static safety audit for `.rs` DSL package and share-link sources.
///
/// Strips line/block comments and string/char literals before inspecting identifiers, `use`
/// imports, path prefixes, and forbidden compile-time/host macros so comments or descriptions
/// mentioning `unsafe` or file paths do not false-positive while real disallowed constructs
/// refuse deterministically.
pub fn validate_dsl_source_safety(source: &str) -> Result<(), PluginError> {
    let stripped = strip_rust_comments_and_literals(source);
    let bytes = stripped.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if !(bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        let ident = &stripped[start..i];
        match ident {
            "unsafe" => {
                return Err(PluginError::DisallowedSourceConstruct {
                    construct: "unsafe".to_owned(),
                    reason: "unsafe Rust code is forbidden in Cadio .rs packages".to_owned(),
                });
            }
            "extern" => {
                return Err(PluginError::DisallowedSourceConstruct {
                    construct: "extern".to_owned(),
                    reason: "extern crates and FFI blocks are forbidden in Cadio .rs packages"
                        .to_owned(),
                });
            }
            "use" => {
                let mut end = i;
                while end < bytes.len() && bytes[end] != b';' {
                    end += 1;
                }
                let import_path = stripped[i..end].trim();
                validate_allowed_use_import(import_path)?;
                i = end;
            }
            "include" | "include_str" | "include_bytes" | "env" | "option_env" => {
                let mut look = i;
                while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                    look += 1;
                }
                if look < bytes.len() && bytes[look] == b'!' {
                    return Err(PluginError::DisallowedSourceConstruct {
                        construct: format!("{ident}!"),
                        reason: "filesystem and environment macros are forbidden in .rs packages"
                            .to_owned(),
                    });
                }
            }
            "std" | "core" | "alloc" => {
                let mut look = i;
                while look < bytes.len() && bytes[look].is_ascii_whitespace() {
                    look += 1;
                }
                if stripped[look..].starts_with("::") {
                    let mut seg_start = look + 2;
                    while seg_start < bytes.len() && bytes[seg_start].is_ascii_whitespace() {
                        seg_start += 1;
                    }
                    let mut seg_end = seg_start;
                    while seg_end < bytes.len()
                        && (bytes[seg_end].is_ascii_alphanumeric() || bytes[seg_end] == b'_')
                    {
                        seg_end += 1;
                    }
                    let module = &stripped[seg_start..seg_end];
                    if matches!(
                        module,
                        "fs" | "net"
                            | "process"
                            | "env"
                            | "io"
                            | "os"
                            | "ffi"
                            | "ptr"
                            | "mem"
                            | "thread"
                            | "time"
                            | "path"
                    ) {
                        return Err(PluginError::DisallowedSourceConstruct {
                            construct: format!("{ident}::{module}"),
                            reason: "host I/O, process, network, and low-level memory modules are forbidden in .rs packages".to_owned(),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_allowed_use_import(raw_path: &str) -> Result<(), PluginError> {
    let normalized: String = raw_path.chars().filter(|c| !c.is_whitespace()).collect();
    let trimmed = normalized.strip_prefix("::").unwrap_or(&normalized);
    let allowed = trimmed == "cadio_design"
        || trimmed.starts_with("cadio_design::")
        || trimmed == "std::f64::consts"
        || trimmed.starts_with("std::f64::consts::")
        || trimmed == "core::f64::consts"
        || trimmed.starts_with("core::f64::consts::");
    if !allowed {
        return Err(PluginError::DisallowedSourceConstruct {
            construct: format!("use {raw_path}"),
            reason:
                "only `cadio_design::*` and `std::f64::consts::*` imports are permitted in .rs packages"
                    .to_owned(),
        });
    }
    Ok(())
}

/// Replace Rust comments (`//`, `/* ... */` nested) and string/char literals with ASCII spaces
/// while preserving code tokens and offsets.
pub(crate) fn strip_rust_comments_and_literals(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;

    while i < bytes.len() {
        // Line comment `// ...`
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            out.push(b' ');
            out.push(b' ');
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                out.push(b' ');
                i += 1;
            }
            continue;
        }
        // Nested block comment `/* ... */`
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let mut depth = 1usize;
            out.push(b' ');
            out.push(b' ');
            i += 2;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    out.push(b' ');
                    out.push(b' ');
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    out.push(b' ');
                    out.push(b' ');
                    i += 2;
                } else {
                    out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                    i += 1;
                }
            }
            continue;
        }
        // Raw string literal `r"..."` or `r#"..."#` (or `br"..."`)
        if (bytes[i] == b'r' || (bytes[i] == b'b' && bytes.get(i + 1) == Some(&b'r')))
            && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_'))
        {
            let prefix_len = if bytes[i] == b'b' { 2 } else { 1 };
            let mut hashes = 0usize;
            let mut cursor = i + prefix_len;
            while cursor < bytes.len() && bytes[cursor] == b'#' {
                hashes += 1;
                cursor += 1;
            }
            if bytes.get(cursor) == Some(&b'"') {
                out.resize(out.len() + (cursor - i + 1), b' ');
                i = cursor + 1;
                while i < bytes.len() {
                    if bytes[i] == b'"' {
                        let mut matched = 0usize;
                        while matched < hashes && bytes.get(i + 1 + matched) == Some(&b'#') {
                            matched += 1;
                        }
                        if matched == hashes {
                            out.resize(out.len() + hashes + 1, b' ');
                            i += 1 + hashes;
                            break;
                        }
                    }
                    out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                    i += 1;
                }
                continue;
            }
        }
        // Standard string literal `"..."`
        if bytes[i] == b'"' {
            out.push(b' ');
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    out.push(b' ');
                    out.push(b' ');
                    i += 2;
                } else if bytes[i] == b'"' {
                    out.push(b' ');
                    i += 1;
                    break;
                } else {
                    out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                    i += 1;
                }
            }
            continue;
        }
        // Character literal `'a'` or `'\''` (leave lifetimes like `'a` intact)
        if bytes[i] == b'\'' {
            if bytes.get(i + 1) == Some(&b'\\') {
                let mut end = i + 2;
                while end < bytes.len() && end <= i + 8 && bytes[end] != b'\'' {
                    end += 1;
                }
                if bytes.get(end) == Some(&b'\'') {
                    out.resize(out.len() + (end - i + 1), b' ');
                    i = end + 1;
                    continue;
                }
            } else if bytes.get(i + 2) == Some(&b'\'') {
                out.extend_from_slice(b"   ");
                i += 3;
                continue;
            }
        }

        out.push(bytes[i]);
        i += 1;
    }

    String::from_utf8_lossy(&out).into_owned()
}
