//! Projected source lines and writable numeric bindings shared by both desktop editors.
use crate::session::Session;
use serde_json::Value;

/// One numeric literal token inside a Document Program line's `<params_json>` object.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SourceLiteralToken {
    pub nth: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub key: Option<String>,
    pub literal: String,
    pub value: f64,
}

/// Parsed metadata for a single 1-based line in `text_buffer`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SourceLineMeta {
    pub line: usize,
    pub line_byte_start: usize,
    pub record_id: Option<String>,
    pub command: Option<String>,
    pub created: Vec<String>,
    pub target: Vec<String>,
    pub literals: Vec<SourceLiteralToken>,
}

#[derive(Clone, Debug)]
pub(crate) struct AuthoredWritableToken {
    pub byte_start: usize,
    pub byte_end: usize,
    pub ownership: cadio_design::AstOwnership,
}

#[derive(Clone, Debug)]
pub(crate) struct AuthoredLockBadge {
    pub label: String,
    pub error_message: String,
}

pub(crate) fn format_source_literal(value: f64, template: &str) -> String {
    let clean = if value == 0.0 { 0.0 } else { value };
    let is_int_template =
        !template.contains('.') && !template.contains('e') && !template.contains('E');
    if is_int_template && (clean - clean.round()).abs() < 1e-9 {
        return format!("{}", clean.round() as i64);
    }
    let formatted = format!("{clean:.4}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    if trimmed.contains('.') {
        trimmed.to_owned()
    } else {
        format!("{trimmed}.0")
    }
}

fn find_json_object_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(start) != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
        } else {
            match b {
                b'"' => in_string = true,
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(i + 1);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

fn is_constraint_scalar_path(key_stack: &[Option<String>]) -> bool {
    matches!(
        key_stack,
        [Some(c1), Some(c2), Some(field)]
            if c1 == "constraints"
                && c2 == "constraints"
                && matches!(field.as_str(), "value" | "x" | "y")
    )
}

fn scan_json_number_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    if bytes.get(i) == Some(&b'-') {
        i += 1;
    }
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if bytes.get(i) == Some(&b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut exp = i + 1;
        if matches!(bytes.get(exp), Some(b'+' | b'-')) {
            exp += 1;
        }
        if bytes.get(exp).is_some_and(u8::is_ascii_digit) {
            i = exp;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
        }
    }
    i
}

fn scan_json_numbers(
    slice: &str,
    base_offset: usize,
    constraints_scalars_only: bool,
) -> Vec<SourceLiteralToken> {
    let bytes = slice.as_bytes();
    let mut tokens = Vec::new();
    let mut key_stack: Vec<Option<String>> = Vec::new();
    let mut expecting_key = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        match b {
            b'{' => {
                key_stack.push(None);
                expecting_key = true;
                i += 1;
            }
            b'}' => {
                key_stack.pop();
                expecting_key = false;
                i += 1;
            }
            b'[' => {
                let parent_key = key_stack.last().cloned().flatten();
                key_stack.push(parent_key);
                expecting_key = false;
                i += 1;
            }
            b']' => {
                key_stack.pop();
                expecting_key = false;
                i += 1;
            }
            b',' => {
                expecting_key = true;
                i += 1;
            }
            b':' => {
                expecting_key = false;
                i += 1;
            }
            b'"' => {
                let str_start = i;
                i += 1;
                let mut escaped = false;
                while i < bytes.len() {
                    if escaped {
                        escaped = false;
                    } else if bytes[i] == b'\\' {
                        escaped = true;
                    } else if bytes[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                let mut lookahead = i;
                while lookahead < bytes.len() && bytes[lookahead].is_ascii_whitespace() {
                    lookahead += 1;
                }
                if bytes.get(lookahead) == Some(&b':')
                    && let Ok(decoded) = serde_json::from_str::<String>(&slice[str_start..i])
                    && let Some(top) = key_stack.last_mut()
                {
                    *top = Some(decoded);
                }
                let _ = expecting_key;
            }
            c if (c == b'-' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
                || c.is_ascii_digit() =>
            {
                let num_start = i;
                i = scan_json_number_end(bytes, i);
                let lit = &slice[num_start..i];
                if let Ok(value) = lit.parse::<f64>()
                    && value.is_finite()
                    && (!constraints_scalars_only || is_constraint_scalar_path(&key_stack))
                {
                    let nth = tokens.len();
                    tokens.push(SourceLiteralToken {
                        nth,
                        byte_start: base_offset + num_start,
                        byte_end: base_offset + i,
                        key: key_stack.last().cloned().flatten(),
                        literal: lit.to_owned(),
                        value,
                    });
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    tokens
}

pub(crate) fn parse_source_lines(text: &str) -> Vec<SourceLineMeta> {
    let mut metas = Vec::new();
    let mut offset = 0usize;
    for (index, raw_line) in text.split_inclusive('\n').enumerate() {
        let line_byte_start = offset;
        offset += raw_line.len();
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let line_num = index + 1;

        let mut meta = SourceLineMeta {
            line: line_num,
            line_byte_start,
            record_id: None,
            command: None,
            created: Vec::new(),
            target: Vec::new(),
            literals: Vec::new(),
        };

        if let Some(after_plus) = line.strip_prefix("+ ") {
            let mut parts = after_plus.splitn(3, ' ');
            let record_id = parts.next().unwrap_or_default();
            let command = parts.next().unwrap_or_default();
            let rest = parts.next().unwrap_or_default();
            if !record_id.is_empty() && !command.is_empty() {
                meta.record_id = Some(record_id.to_owned());
                meta.command = Some(command.to_owned());
                let rest_rel_start = line.len() - rest.len();
                let mut params_end_rel = rest_rel_start;
                if rest.starts_with('{')
                    && let Some(end) = find_json_object_end(line, rest_rel_start)
                {
                    params_end_rel = end;
                    let params_slice = &line[rest_rel_start..end];
                    meta.literals = scan_json_numbers(
                        params_slice,
                        line_byte_start + rest_rel_start,
                        command == "doc.set_constraints",
                    );
                    if let Ok(params_val) = serde_json::from_str::<Value>(params_slice) {
                        meta.target = crate::review::extract_entity_params(&params_val);
                    }
                }
                let tail = line[params_end_rel..].trim();
                let tail_before_at = match tail.rsplit_once(" @ ") {
                    Some((head, _)) => head.trim(),
                    None => tail,
                };
                if let Some((_, resolved_json)) = tail_before_at.split_once("->")
                    && let Ok(Value::Object(map)) = serde_json::from_str(resolved_json.trim())
                {
                    if let Some(created) = map.get("created").and_then(Value::as_array) {
                        meta.created = created
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect();
                    }
                    if let Some(target) = map.get("target").and_then(Value::as_array) {
                        let resolved_targets: Vec<String> = target
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect();
                        if !resolved_targets.is_empty() {
                            meta.target = resolved_targets;
                        }
                    }
                }
            }
        }
        metas.push(meta);
    }
    metas
}

pub(crate) fn entity_matches_statement(eid: &str, part: &str, feature: &str) -> bool {
    let segs: Vec<&str> = eid.split('/').collect();
    segs.windows(2).any(|pair| {
        let p = pair[0].split('#').next().unwrap_or(pair[0]);
        let f = pair[1].split('#').next().unwrap_or(pair[1]);
        p == part && f == feature
    })
}

pub(crate) fn active_design_file(
    project: &crate::session::design::Project,
    reveal: Option<&(String, usize, String)>,
) -> String {
    if let Some((file, _, _)) = reveal {
        return file.clone();
    }
    if let Some(at) = project
        .document
        .program
        .iter()
        .find_map(|record| record.at.as_ref())
    {
        return at.file.clone();
    }
    project
        .manifest
        .entries
        .first()
        .cloned()
        .unwrap_or_default()
}

pub(crate) fn source_line_entities(session: &Session, text: &str, line: usize) -> Vec<String> {
    let drawn = drawn_entity_ids(session);
    let metas = parse_source_lines(text);
    let Some(meta) = line.checked_sub(1).and_then(|idx| metas.get(idx)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let push_drawn = |ids: &[String], dest: &mut Vec<String>| {
        for id in ids {
            if drawn.iter().any(|candidate| candidate == id)
                && !dest.iter().any(|existing| existing == id)
            {
                dest.push(id.clone());
            }
        }
    };
    push_drawn(&meta.created, &mut out);
    if out.is_empty()
        && let Some(record_id) = &meta.record_id
    {
        push_drawn(std::slice::from_ref(record_id), &mut out);
    }
    if out.is_empty() {
        push_drawn(&meta.target, &mut out);
    }
    out
}

pub(crate) fn rust_source_snapshot(
    session: &Session,
    program_source: &str,
) -> (String, Option<cadio_design::LiftedDesign>, bool) {
    if let Some(authored) = session.authored_rust_source() {
        return (authored.to_owned(), None, false);
    }
    if let Some(project) = session.design() {
        let active_file = active_design_file(project, session.design_reveal());
        if !active_file.is_empty()
            && let Ok(text) = std::fs::read_to_string(project.dir.join(&active_file))
        {
            return (text, None, true);
        }
    }
    let doc = cadio_model::Document::parse(program_source)
        .unwrap_or_else(|_| crate::session::program::save(session));
    let lifted = cadio_design::lift_document(&doc);
    (lifted.source.clone(), Some(lifted), false)
}

pub(crate) fn authored_rust_line_items(
    session: &Session,
    authored: &str,
    target_line: usize,
) -> (Vec<AuthoredWritableToken>, Vec<AuthoredLockBadge>) {
    let Some(bindings) = session.ast_bindings() else {
        return (Vec::new(), Vec::new());
    };
    let mut writable: Vec<AuthoredWritableToken> = Vec::new();
    let mut locked: Vec<AuthoredLockBadge> = Vec::new();
    for (_, ownership) in bindings.iter() {
        match ownership {
            cadio_design::AstOwnership::DirectLiteral {
                line,
                byte_start,
                byte_end,
                ..
            } if *line == target_line && *byte_start < *byte_end && *byte_end <= authored.len() => {
                writable.push(AuthoredWritableToken {
                    byte_start: *byte_start,
                    byte_end: *byte_end,
                    ownership: ownership.clone(),
                });
            }
            cadio_design::AstOwnership::SingleVar {
                def_line,
                byte_start,
                byte_end,
                ..
            } if *def_line == target_line
                && *byte_start < *byte_end
                && *byte_end <= authored.len() =>
            {
                writable.push(AuthoredWritableToken {
                    byte_start: *byte_start,
                    byte_end: *byte_end,
                    ownership: ownership.clone(),
                });
            }
            cadio_design::AstOwnership::FormulaLocked { expr, line, .. }
                if *line == target_line
                    && !expr.starts_with("implicit ")
                    && !expr.starts_with("Placement::origin()") =>
            {
                locked.push(AuthoredLockBadge {
                    label: format!("= {expr}"),
                    error_message: cadio_design::EditError::FormulaLocked {
                        expr: expr.clone(),
                        line: *line,
                    }
                    .to_string(),
                });
            }
            cadio_design::AstOwnership::LoopLocked {
                loop_line, expr, ..
            } if *loop_line == target_line => {
                locked.push(AuthoredLockBadge {
                    label: format!("loop L{loop_line}"),
                    error_message: cadio_design::EditError::LoopLocked {
                        expr: expr.clone(),
                        loop_line: *loop_line,
                    }
                    .to_string(),
                });
            }
            _ => {}
        }
    }
    writable.sort_by_key(|item| (item.byte_start, item.byte_end));
    writable.dedup_by(|a, b| a.byte_start == b.byte_start && a.byte_end == b.byte_end);
    locked.sort_by(|a, b| a.label.cmp(&b.label));
    locked.dedup_by(|a, b| a.label == b.label);
    (writable, locked)
}

pub(crate) fn rust_line_entities(
    session: &Session,
    program_source: &str,
    line: usize,
) -> Vec<String> {
    if session.authored_rust_source().is_some() {
        let drawn = drawn_entity_ids(session);
        let mut out = Vec::new();
        let push_drawn = |candidate: &str, dest: &mut Vec<String>| {
            if drawn.iter().any(|d| d == candidate) && !dest.iter().any(|d| d == candidate) {
                dest.push(candidate.to_owned());
            }
        };
        for (idx, record) in session.program().iter().enumerate() {
            let record_line = record.at.as_ref().map(|at| at.line as usize);
            let ownership_hits = session.ast_bindings().is_some_and(|map| {
                map.for_record(idx).into_iter().any(|(_, own)| match own {
                    cadio_design::AstOwnership::DirectLiteral { line: ln, .. }
                    | cadio_design::AstOwnership::FormulaLocked { line: ln, .. } => *ln == line,
                    cadio_design::AstOwnership::SingleVar { def_line, .. } => *def_line == line,
                    cadio_design::AstOwnership::LoopLocked { loop_line, .. } => *loop_line == line,
                })
            });
            if record_line == Some(line) || ownership_hits {
                push_drawn(&record.id, &mut out);
                if let Some(created) = record.resolved.get("created") {
                    for id in created {
                        push_drawn(id, &mut out);
                    }
                }
                if let Some(target) = record.resolved.get("target") {
                    for id in target {
                        push_drawn(id, &mut out);
                    }
                }
                if let Some(id) = record.params.get("id").and_then(Value::as_str) {
                    push_drawn(id, &mut out);
                }
            }
        }
        return out;
    }
    let (_, lifted, project_backed) = rust_source_snapshot(session, program_source);
    if project_backed {
        return design_line_entities(session, line);
    }
    let Some(lifted) = lifted else {
        return Vec::new();
    };
    let drawn = drawn_entity_ids(session);
    let mut out = Vec::new();
    for link in lifted.line_links.iter().filter(|l| l.line == line) {
        for id in &link.entity_ids {
            if drawn.iter().any(|candidate| candidate == id)
                && !out.iter().any(|existing| existing == id)
            {
                out.push(id.clone());
            }
        }
    }
    out
}

fn drawn_entity_ids(session: &Session) -> Vec<String> {
    session
        .scene()
        .into_iter()
        .filter(crate::gpu::drawn)
        .map(|e| e.id.to_string())
        .collect()
}

pub(crate) fn design_line_entities(session: &Session, line: usize) -> Vec<String> {
    let Some(project) = session.design() else {
        return Vec::new();
    };
    let active_file = active_design_file(project, session.design_reveal());
    let Ok(source_text) = std::fs::read_to_string(project.dir.join(&active_file)) else {
        return Vec::new();
    };
    let Ok(statements) = cadio_design::locate_statements(&source_text) else {
        return Vec::new();
    };
    let drawn = drawn_entity_ids(session);
    let mut out = Vec::new();
    for stmt in &statements {
        let matches_line =
            (stmt.start_line <= line && line <= stmt.end_line) || stmt.loop_line == Some(line);
        if !matches_line {
            continue;
        }
        let query = format!("{}/{}", stmt.part, stmt.feature);
        for id in &drawn {
            if (id == &query
                || id.starts_with(&format!("{query}/"))
                || entity_matches_statement(id, &stmt.part, &stmt.feature))
                && !out.contains(id)
            {
                out.push(id.clone());
            }
        }
    }
    out
}
