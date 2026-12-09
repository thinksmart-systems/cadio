//! Side inspector panes beside the viewport: text source, diff, agent journal, BOM, and design.

use gpui_kit::{
    Div, FontWeight, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Rgba,
    Stateful, div, prelude::*, px,
};
use serde_json::{Value, json};

use crate::handles::{named, named_command, named_disabled, named_div};
use crate::session::builtin::AgentFilterName;
use crate::theme::Tokens;

use super::Shell;

/// One numeric literal token inside a Document Program line's `<params_json>` object.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SourceLiteralToken {
    pub nth: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub key: Option<String>,
    pub literal: String,
    pub value: f64,
}

/// Parsed metadata for a single 1-based line in `text_buffer`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SourceLineMeta {
    pub line: usize,
    pub line_byte_start: usize,
    pub record_id: Option<String>,
    pub command: Option<String>,
    pub created: Vec<String>,
    pub target: Vec<String>,
    pub literals: Vec<SourceLiteralToken>,
}

pub(super) struct BuiltTextPane {
    pub pane: Stateful<Div>,
    pub status_chip: Option<Div>,
    pub copy_btn: Option<Stateful<Div>>,
}

/// Active live scrub or inline edit state on a writable Rust AST binding (`DirectLiteral` / `SingleVar`).
#[derive(Clone, Debug)]
pub(super) struct RustScrubState {
    pub line: usize,
    pub nth: usize,
    pub ownership: cadio_design::AstOwnership,
    pub original_rust_source: String,
    pub original_literal: String,
    pub original_value: f64,
    pub current_rust_source: String,
    pub current_literal: String,
    pub typing: Option<String>,
    pub steps: i32,
}

/// Drag/click tracking for a read-only `FormulaLocked` or `LoopLocked` badge.
#[derive(Clone, Debug)]
pub(super) struct LockedBadgeDrag {
    pub start_x: f32,
    pub message: String,
    pub line: usize,
    pub moved: bool,
}

#[derive(Clone, Debug)]
pub(super) struct AuthoredWritableToken {
    pub byte_start: usize,
    pub byte_end: usize,
    pub ownership: cadio_design::AstOwnership,
}

#[derive(Clone, Debug)]
pub(super) struct AuthoredLockBadge {
    pub label: String,
    pub error_message: String,
}

/// Active live scrub or inline edit state on a Document Program numeric literal in `text_pane`.
#[derive(Clone, Debug)]
pub(super) struct SourceLiteralEdit {
    pub line: usize,
    pub nth: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub start_x: f32,
    pub original_buffer: String,
    pub original_literal: String,
    pub original_value: f64,
    pub current_literal: String,
    pub typing: Option<String>,
    pub steps: i32,
}

impl SourceLiteralEdit {
    pub fn preview_text(&self) -> String {
        let mut preview = self.original_buffer.clone();
        if self.byte_start <= self.byte_end && self.byte_end <= preview.len() {
            preview.replace_range(self.byte_start..self.byte_end, &self.current_literal);
        }
        preview
    }

    pub fn display_text(&self) -> String {
        if self.typing.is_some() {
            format!("{}|", self.current_literal)
        } else {
            self.current_literal.clone()
        }
    }
}

pub(super) fn format_source_literal(value: f64, template: &str) -> String {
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

pub(super) fn parse_source_lines(text: &str) -> Vec<SourceLineMeta> {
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
                        meta.target = super::canvas::extract_entity_params(&params_val);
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

/// A source number the pointer is dragging: which statement, which number on it, and the value the
/// gesture started from, so the number the person sees follows the pointer and not the reloads
/// between them.
#[derive(Clone)]
pub(super) struct LiteralDrag {
    pub path: String,
    pub part: String,
    pub feature: String,
    pub nth: usize,
    /// The number as the source writes it: that text is what the edit replaces, and `0.60` would
    /// not be found in a line that says `0.6`.
    pub literal: String,
    pub start_x: f32,
    pub start_value: f64,
    pub steps: i32,
}

/// Pointer travel per step of a dragged source number, in device pixels.
const LITERAL_STEP_PIXELS: f32 = 12.0;
/// What one step of a dragged source number is worth.
const LITERAL_STEP: f64 = 0.25;

#[derive(Clone, Debug)]
pub(super) struct RustLiteralTarget {
    pub line: usize,
    pub nth: usize,
    pub ownership: cadio_design::AstOwnership,
    pub literal: String,
    pub authored_source: String,
}

impl Shell {
    /// Start dragging a source number. A step is a fixed travel, so the same gesture is the same
    /// edit whenever it is made.
    fn begin_literal_drag(
        &mut self,
        target: LiteralDrag,
        event: &MouseDownEvent,
        _window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        self.focused_param = None;
        self.typed = None;
        self.literal_drag = Some(LiteralDrag {
            start_x: f32::from(event.position.x),
            ..target
        });
        cx.notify();
    }

    /// One pointer move while a source number is being dragged: the edit is the statement this
    /// gesture is on, and the value is the one the gesture started from plus the travel.
    pub(super) fn drag_literal(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.literal_drag.clone() else {
            return;
        };
        let travel = f32::from(event.position.x) - drag.start_x;
        let steps = (travel / LITERAL_STEP_PIXELS).round() as i32;
        if steps == drag.steps {
            return;
        }
        let to = format!("{:.2}", drag.start_value + steps as f64 * LITERAL_STEP);
        let params = json!({
            "path": drag.path,
            "part": drag.part,
            "feature": drag.feature,
            "from": drag.literal,
            "nth": drag.nth,
            "to": to,
        });
        let _ = self.call("design.edit", params, cx);
        if let Some(live) = self.literal_drag.as_mut() {
            live.steps = steps;
        }
        cx.notify();
    }

    pub(super) fn source_line_entities(&self, text: &str, line: usize) -> Vec<String> {
        let drawn = self.drawn_entity_ids_list();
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

    fn drawn_entity_ids_list(&self) -> Vec<String> {
        self.session
            .scene()
            .into_iter()
            .filter(crate::gpu::drawn)
            .map(|entity| entity.id.to_string())
            .collect()
    }

    pub(super) fn design_line_entities(&self, line: usize) -> Vec<String> {
        let Some(project) = self.session.design() else {
            return Vec::new();
        };
        let active_file = active_design_file(project, self.session.design_reveal());
        let Ok(source_text) = std::fs::read_to_string(project.dir.join(&active_file)) else {
            return Vec::new();
        };
        let Ok(statements) = cadio_design::locate_statements(&source_text) else {
            return Vec::new();
        };
        let drawn = self.drawn_entity_ids_list();
        let mut out = Vec::new();
        for stmt in &statements {
            let matches_line =
                (stmt.start_line <= line && line <= stmt.end_line) || stmt.loop_line == Some(line);
            if !matches_line {
                continue;
            }
            let query = format!("{}/{}", stmt.part, stmt.feature);
            for id in self.resolve_diagnostic_entities(&query) {
                if !out.contains(&id) {
                    out.push(id);
                }
            }
            for id in &drawn {
                if entity_matches_statement(id, &stmt.part, &stmt.feature) && !out.contains(id) {
                    out.push(id.clone());
                }
            }
        }
        out
    }

    pub(super) fn rust_source_snapshot(
        &self,
        program_source: &str,
    ) -> (String, Option<cadio_design::LiftedDesign>, bool) {
        if let Some(authored) = self.session.authored_rust_source() {
            return (authored.to_owned(), None, false);
        }
        if let Some(project) = self.session.design() {
            let active_file = active_design_file(project, self.session.design_reveal());
            if !active_file.is_empty()
                && let Ok(text) = std::fs::read_to_string(project.dir.join(&active_file))
            {
                return (text, None, true);
            }
        }
        let doc = cadio_model::Document::parse(program_source)
            .unwrap_or_else(|_| crate::session::program::save(&self.session));
        let lifted = cadio_design::lift_document(&doc);
        (lifted.source.clone(), Some(lifted), false)
    }

    pub(super) fn authored_rust_line_items(
        &self,
        authored: &str,
        target_line: usize,
    ) -> (Vec<AuthoredWritableToken>, Vec<AuthoredLockBadge>) {
        let Some(bindings) = self.session.ast_bindings() else {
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
                } if *line == target_line
                    && *byte_start < *byte_end
                    && *byte_end <= authored.len() =>
                {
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

    pub(super) fn linked_authored_rust_lines(&self) -> Vec<usize> {
        let resolved = self.resolved_selection_source_entities();
        let mut out = Vec::new();
        for eid in &resolved {
            for record in self.session.program() {
                let matches = record.id == *eid
                    || record
                        .resolved
                        .get("created")
                        .is_some_and(|ids| ids.iter().any(|id| id == eid))
                    || record
                        .resolved
                        .get("target")
                        .is_some_and(|ids| ids.iter().any(|id| id == eid))
                    || record.params.get("id").and_then(Value::as_str) == Some(eid.as_str());
                if matches && let Some(at) = &record.at {
                    let ln = at.line as usize;
                    if !out.contains(&ln) {
                        out.push(ln);
                    }
                }
            }
        }
        out
    }

    fn rust_line_entities(&self, program_source: &str, line: usize) -> Vec<String> {
        if self.session.authored_rust_source().is_some() {
            let drawn = self.drawn_entity_ids_list();
            let mut out = Vec::new();
            let push_drawn = |candidate: &str, dest: &mut Vec<String>| {
                if drawn.iter().any(|d| d == candidate) && !dest.iter().any(|d| d == candidate) {
                    dest.push(candidate.to_owned());
                }
            };
            for (idx, record) in self.session.program().iter().enumerate() {
                let record_line = record.at.as_ref().map(|at| at.line as usize);
                let ownership_hits = self.session.ast_bindings().is_some_and(|map| {
                    map.for_record(idx).into_iter().any(|(_, own)| match own {
                        cadio_design::AstOwnership::DirectLiteral { line: ln, .. }
                        | cadio_design::AstOwnership::FormulaLocked { line: ln, .. } => *ln == line,
                        cadio_design::AstOwnership::SingleVar { def_line, .. } => *def_line == line,
                        cadio_design::AstOwnership::LoopLocked { loop_line, .. } => {
                            *loop_line == line
                        }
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
        let (_, lifted, project_backed) = self.rust_source_snapshot(program_source);
        if project_backed {
            return self.design_line_entities(line);
        }
        let Some(lifted) = lifted else {
            return Vec::new();
        };
        let drawn = self.drawn_entity_ids_list();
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

    pub(super) fn linked_rust_lines(&self, lifted: &cadio_design::LiftedDesign) -> Vec<usize> {
        let resolved = self.resolved_selection_source_entities();
        let mut out = Vec::new();
        for eid in &resolved {
            for link in &lifted.line_links {
                if (link.record_id == *eid || link.entity_ids.iter().any(|id| id == eid))
                    && !out.contains(&link.line)
                {
                    out.push(link.line);
                }
            }
        }
        out
    }

    fn linked_open_project_lines(&self, src: &str) -> Vec<usize> {
        let Some(project) = self.session.design() else {
            return Vec::new();
        };
        let active_file = active_design_file(project, self.session.design_reveal());
        let statements = cadio_design::locate_statements(src).unwrap_or_default();
        let resolved = self.resolved_selection_source_entities();
        let mut linked_lines: Vec<usize> = Vec::new();
        for eid in &resolved {
            let base_eid = eid.split('#').next().unwrap_or(eid.as_str());
            for stmt in &statements {
                if entity_matches_statement(eid, &stmt.part, &stmt.feature) {
                    if let Some(loop_ln) = stmt.loop_line
                        && !linked_lines.contains(&loop_ln)
                    {
                        linked_lines.push(loop_ln);
                    }
                    for ln in stmt.start_line..=stmt.end_line {
                        if !linked_lines.contains(&ln) {
                            linked_lines.push(ln);
                        }
                    }
                }
            }
            for record in &project.document.program {
                if (record.id == *eid || record.id == base_eid)
                    && let Some(at) = &record.at
                    && at.file == active_file
                {
                    let ln = at.line as usize;
                    if !linked_lines.contains(&ln) {
                        linked_lines.push(ln);
                    }
                }
            }
        }
        linked_lines
    }

    pub(super) fn apply_source_hover_line(&mut self, line: Option<usize>) -> Vec<String> {
        self.source_hover_line = line;
        let entities = match line {
            None => Vec::new(),
            Some(line_num) => {
                if self.text_open && self.source_mode == crate::session::builtin::SourceMode::Rust {
                    let source = if self.text_buffer.is_empty() && !self.text_dirty {
                        crate::session::program::save(&self.session).to_text()
                    } else {
                        self.text_buffer.clone()
                    };
                    self.rust_line_entities(&source, line_num)
                } else if self.text_open || self.session.design().is_none() {
                    let source = if self.text_buffer.is_empty() && !self.text_dirty {
                        crate::session::program::save(&self.session).to_text()
                    } else {
                        self.text_buffer.clone()
                    };
                    self.source_line_entities(&source, line_num)
                } else {
                    self.design_line_entities(line_num)
                }
            }
        };
        self.source_hover_entities = entities.clone();
        let primary_pick = entities.first().map(|id| cadio_viewer::Pick {
            entity: cadio_viewer::EntityId::new(id),
            kind: cadio_viewer::PickKind::Face,
            index: 0,
            depth: 0.0,
        });
        self.session.view_mut().selection_mut().hover(primary_pick);
        entities
    }

    pub(super) fn resolved_selection_source_entities(&self) -> Vec<String> {
        let mut out = Vec::new();
        for pick in self.session.view().selection().picks() {
            let entity_id = pick.entity.to_string();
            let resolved = if pick.kind == cadio_viewer::PickKind::Face {
                self.session
                    .face_owner(&entity_id, pick.index)
                    .unwrap_or(entity_id)
            } else {
                entity_id
            };
            if !out.contains(&resolved) {
                out.push(resolved);
            }
        }
        out
    }

    fn linked_text_lines(&self, metas: &[SourceLineMeta]) -> Vec<usize> {
        let resolved = self.resolved_selection_source_entities();
        let mut lines = Vec::new();
        for eid in &resolved {
            let mut matched: Vec<usize> = metas
                .iter()
                .filter(|meta| {
                    meta.created.iter().any(|id| id == eid)
                        || meta.record_id.as_deref() == Some(eid.as_str())
                })
                .map(|meta| meta.line)
                .collect();
            if matched.is_empty() {
                matched = metas
                    .iter()
                    .filter(|meta| meta.target.iter().any(|id| id == eid))
                    .map(|meta| meta.line)
                    .collect();
            } else {
                for meta in metas {
                    if meta.command.as_deref() == Some("doc.set_constraints")
                        && meta.target.iter().any(|id| id == eid)
                    {
                        matched.push(meta.line);
                    }
                }
            }
            for line in matched {
                if !lines.contains(&line) {
                    lines.push(line);
                }
            }
        }
        lines
    }

    pub fn linked_source_lines(&self) -> Vec<usize> {
        let source = self
            .source_edit
            .as_ref()
            .map(|edit| edit.original_buffer.as_str())
            .unwrap_or(&self.text_buffer);
        let metas = parse_source_lines(source);
        self.linked_text_lines(&metas)
    }

    pub(super) fn sync_source_scroll_to_selection(&mut self) {
        if self.text_open {
            if !self.text_dirty && self.source_edit.is_none() {
                self.sync_text_buffer_if_clean();
            }
            let primary_line = if self.source_mode == crate::session::builtin::SourceMode::Rust {
                if self.session.authored_rust_source().is_some() {
                    self.linked_authored_rust_lines().first().copied()
                } else {
                    let (src, lifted, _) = self.rust_source_snapshot(&self.text_buffer);
                    if let Some(lifted) = lifted {
                        self.linked_rust_lines(&lifted).first().copied()
                    } else {
                        self.linked_open_project_lines(&src).first().copied()
                    }
                }
            } else {
                let metas = parse_source_lines(&self.text_buffer);
                self.linked_text_lines(&metas).first().copied()
            };
            if let Some(primary_line) = primary_line {
                self.pending_text_scroll
                    .set(Some(primary_line.saturating_sub(1)));
            }
        }
        if let Some(project) = self.session.design() {
            let resolved = self.resolved_selection_source_entities();
            if let Some(primary) = resolved.first() {
                let base_primary = primary.split('#').next().unwrap_or(primary);
                let record = project
                    .document
                    .program
                    .iter()
                    .find(|record| record.id == *primary || record.id == base_primary);
                if let Some(at) = record.and_then(|record| record.at.clone()) {
                    let mut target_line = at.line as usize;
                    if let Ok(src) = std::fs::read_to_string(project.dir.join(&at.file))
                        && let Ok(stmts) = cadio_design::locate_statements(&src)
                        && let Some(stmt) = stmts.iter().find(|stmt| {
                            entity_matches_statement(primary, &stmt.part, &stmt.feature)
                        })
                    {
                        target_line = stmt.loop_line.unwrap_or(stmt.start_line);
                    }
                    let reveal_at = format!("{}:{target_line}", at.file);
                    let _ = self.session.reveal_source(&reveal_at);
                    self.pending_design_scroll
                        .set(Some(target_line.saturating_sub(1)));
                } else {
                    let active_file = active_design_file(project, self.session.design_reveal());
                    if !active_file.is_empty()
                        && let Ok(src) = std::fs::read_to_string(project.dir.join(&active_file))
                        && let Ok(stmts) = cadio_design::locate_statements(&src)
                        && let Some(stmt) = stmts.iter().find(|stmt| {
                            entity_matches_statement(primary, &stmt.part, &stmt.feature)
                        })
                    {
                        let target_line = stmt.loop_line.unwrap_or(stmt.start_line);
                        let reveal_at = format!("{active_file}:{target_line}");
                        let _ = self.session.reveal_source(&reveal_at);
                        self.pending_design_scroll
                            .set(Some(target_line.saturating_sub(1)));
                    }
                }
            }
        }
    }

    pub(super) fn begin_source_literal_edit(
        &mut self,
        line: usize,
        nth: usize,
        token: SourceLiteralToken,
        event: &MouseDownEvent,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        let same_target = self
            .source_edit
            .as_ref()
            .is_some_and(|edit| edit.line == line && edit.nth == nth);
        if !same_target {
            if let Some(old) = self.source_edit.take() {
                self.text_buffer = old.original_buffer;
                self.clear_task_preview_cache();
            }
            self.source_edit = Some(SourceLiteralEdit {
                line,
                nth,
                byte_start: token.byte_start,
                byte_end: token.byte_end,
                start_x: f32::from(event.position.x),
                original_buffer: self.text_buffer.clone(),
                original_literal: token.literal.clone(),
                original_value: token.value,
                current_literal: token.literal,
                typing: None,
                steps: 0,
            });
        } else if let Some(edit) = self.source_edit.as_mut() {
            edit.start_x = f32::from(event.position.x);
            edit.steps = 0;
        }
        self.source_edit_dragging = true;
        self.focused_param = None;
        self.typed = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn drag_source_literal(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.source_edit_dragging {
            return;
        }
        let Some(edit) = self.source_edit.as_mut() else {
            return;
        };
        let travel = f32::from(event.position.x) - edit.start_x;
        let steps = (travel / LITERAL_STEP_PIXELS).round() as i32;
        if steps == edit.steps {
            return;
        }
        let next_value = edit.original_value + f64::from(steps) * LITERAL_STEP;
        if !next_value.is_finite() {
            return;
        }
        let next_literal = format_source_literal(next_value, &edit.original_literal);
        let edit_line = edit.line;
        edit.steps = steps;
        edit.current_literal = next_literal;
        edit.typing = None;
        let preview_text = edit.preview_text();
        self.text_buffer = preview_text.clone();
        self.refresh_source_preview(&preview_text);
        if self.text_open {
            self.pending_text_scroll
                .set(Some(edit_line.saturating_sub(1)));
        }
        cx.notify();
    }

    pub(super) fn begin_rust_literal_edit(
        &mut self,
        target: RustLiteralTarget,
        event: &MouseDownEvent,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) {
        let RustLiteralTarget {
            line,
            nth,
            ownership,
            literal,
            authored_source,
        } = target;
        let same_target = self
            .rust_scrub
            .as_ref()
            .is_some_and(|edit| edit.line == line && edit.nth == nth);
        let value = ownership.value();
        if !same_target {
            if let Some(old) = self.source_edit.take() {
                self.text_buffer = old.original_buffer;
                self.clear_task_preview_cache();
            }
            self.rust_scrub = Some(RustScrubState {
                line,
                nth,
                ownership,
                original_rust_source: authored_source.clone(),
                original_literal: literal.clone(),
                original_value: value,
                current_rust_source: authored_source,
                current_literal: literal.clone(),
                typing: None,
                steps: 0,
            });
            self.source_edit = Some(SourceLiteralEdit {
                line,
                nth,
                byte_start: 0,
                byte_end: 0,
                start_x: f32::from(event.position.x),
                original_buffer: self.text_buffer.clone(),
                original_literal: literal.clone(),
                original_value: value,
                current_literal: literal,
                typing: None,
                steps: 0,
            });
        } else if let Some(scrub) = self.rust_scrub.as_mut() {
            scrub.steps = 0;
            if let Some(edit) = self.source_edit.as_mut() {
                edit.start_x = f32::from(event.position.x);
                edit.steps = 0;
            }
        }
        self.source_edit_dragging = true;
        self.focused_param = None;
        self.typed = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn drag_rust_literal(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(mut scrub) = self.rust_scrub.clone() else {
            return;
        };
        let start_x = self
            .source_edit
            .as_ref()
            .map(|edit| edit.start_x)
            .unwrap_or(0.0);
        let travel = f32::from(event.position.x) - start_x;
        let steps = (travel / LITERAL_STEP_PIXELS).round() as i32;
        if steps == scrub.steps {
            return;
        }
        let next_value = scrub.original_value + f64::from(steps) * LITERAL_STEP;
        if !next_value.is_finite() {
            return;
        }
        let Ok(rewritten) = cadio_design::rewrite_ast_binding(
            &scrub.original_rust_source,
            &scrub.ownership,
            next_value,
        ) else {
            return;
        };
        let next_literal = format_source_literal(next_value, &scrub.original_literal);
        let edit_line = scrub.line;
        scrub.steps = steps;
        scrub.current_literal = next_literal.clone();
        scrub.current_rust_source = rewritten.clone();
        scrub.typing = None;
        self.rust_scrub = Some(scrub);
        if let Some(edit) = self.source_edit.as_mut() {
            edit.steps = steps;
            edit.current_literal = next_literal;
            edit.typing = None;
        }
        self.refresh_rust_preview(&rewritten);
        if self.text_open {
            self.pending_text_scroll
                .set(Some(edit_line.saturating_sub(1)));
        }
        cx.notify();
    }

    pub(super) fn end_source_literal_drag(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.source_edit_dragging {
            return false;
        }
        self.source_edit_dragging = false;
        let dragged = self
            .rust_scrub
            .as_ref()
            .is_some_and(|scrub| scrub.steps != 0)
            || self
                .source_edit
                .as_ref()
                .is_some_and(|edit| edit.steps != 0);
        if dragged {
            let _ = self.call("ui.source_scrub", json!({ "commit": true }), cx);
        }
        cx.notify();
        true
    }

    pub(super) fn source_literal_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if let Some(scrub) = self.rust_scrub.as_mut() {
            let key = event.keystroke.key.as_str();
            match key {
                "enter" | "return" => {
                    let _ = self.call("ui.source_scrub", json!({ "commit": true }), cx);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "escape" => {
                    let _ = self.call("ui.source_scrub_cancel", json!({}), cx);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "backspace" => {
                    let edit_line = scrub.line;
                    let mut buf = scrub
                        .typing
                        .take()
                        .unwrap_or_else(|| scrub.current_literal.clone());
                    buf.pop();
                    scrub.current_literal = buf.clone();
                    scrub.typing = Some(buf.clone());
                    scrub.steps = 0;
                    if let Ok(val) = buf.trim().parse::<f64>()
                        && let Ok(rewritten) = cadio_design::rewrite_ast_binding(
                            &scrub.original_rust_source,
                            &scrub.ownership,
                            val,
                        )
                    {
                        scrub.current_rust_source = rewritten.clone();
                        self.refresh_rust_preview(&rewritten);
                    }
                    if let Some(edit) = self.source_edit.as_mut() {
                        edit.current_literal = buf.clone();
                        edit.typing = Some(buf);
                        edit.steps = 0;
                    }
                    if self.text_open {
                        self.pending_text_scroll
                            .set(Some(edit_line.saturating_sub(1)));
                    }
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                _ => {}
            }
            let typed = event.keystroke.key_char.as_deref().unwrap_or_default();
            if !typed.is_empty()
                && typed
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '.' || c == '-')
            {
                let edit_line = scrub.line;
                let mut buf = scrub.typing.take().unwrap_or_default();
                buf.push_str(typed);
                scrub.current_literal = buf.clone();
                scrub.typing = Some(buf.clone());
                scrub.steps = 0;
                if let Ok(val) = buf.trim().parse::<f64>()
                    && let Ok(rewritten) = cadio_design::rewrite_ast_binding(
                        &scrub.original_rust_source,
                        &scrub.ownership,
                        val,
                    )
                {
                    scrub.current_rust_source = rewritten.clone();
                    self.refresh_rust_preview(&rewritten);
                }
                if let Some(edit) = self.source_edit.as_mut() {
                    edit.current_literal = buf.clone();
                    edit.typing = Some(buf);
                    edit.steps = 0;
                }
                if self.text_open {
                    self.pending_text_scroll
                        .set(Some(edit_line.saturating_sub(1)));
                }
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        let Some(edit) = self.source_edit.as_mut() else {
            return;
        };
        let key = event.keystroke.key.as_str();
        match key {
            "enter" | "return" => {
                let _ = self.call("ui.source_scrub", json!({ "commit": true }), cx);
                cx.stop_propagation();
                cx.notify();
                return;
            }
            "escape" => {
                let _ = self.call("ui.source_scrub_cancel", json!({}), cx);
                cx.stop_propagation();
                cx.notify();
                return;
            }
            "backspace" => {
                let edit_line = edit.line;
                let mut buf = edit
                    .typing
                    .take()
                    .unwrap_or_else(|| edit.current_literal.clone());
                buf.pop();
                edit.current_literal = buf.clone();
                edit.typing = Some(buf);
                edit.steps = 0;
                let preview_text = edit.preview_text();
                self.text_buffer = preview_text.clone();
                self.refresh_source_preview(&preview_text);
                if self.text_open {
                    self.pending_text_scroll
                        .set(Some(edit_line.saturating_sub(1)));
                }
                cx.stop_propagation();
                cx.notify();
                return;
            }
            _ => {}
        }
        let typed = event.keystroke.key_char.as_deref().unwrap_or_default();
        if !typed.is_empty()
            && typed
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.' || c == '-')
        {
            let edit_line = edit.line;
            let mut buf = edit.typing.take().unwrap_or_default();
            buf.push_str(typed);
            edit.current_literal = buf.clone();
            edit.typing = Some(buf);
            edit.steps = 0;
            let preview_text = edit.preview_text();
            self.text_buffer = preview_text.clone();
            self.refresh_source_preview(&preview_text);
            if self.text_open {
                self.pending_text_scroll
                    .set(Some(edit_line.saturating_sub(1)));
            }
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(super) fn append_source_literal_char(&mut self, text: &str) {
        if let Some(scrub) = self.rust_scrub.as_mut() {
            if !text.is_empty()
                && text
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '.' || c == '-')
            {
                let edit_line = scrub.line;
                let mut buf = scrub.typing.take().unwrap_or_default();
                buf.push_str(text);
                scrub.current_literal = buf.clone();
                scrub.typing = Some(buf.clone());
                scrub.steps = 0;
                if let Ok(val) = buf.trim().parse::<f64>()
                    && let Ok(rewritten) = cadio_design::rewrite_ast_binding(
                        &scrub.original_rust_source,
                        &scrub.ownership,
                        val,
                    )
                {
                    scrub.current_rust_source = rewritten.clone();
                    self.refresh_rust_preview(&rewritten);
                }
                if let Some(edit) = self.source_edit.as_mut() {
                    edit.current_literal = buf.clone();
                    edit.typing = Some(buf);
                    edit.steps = 0;
                }
                if self.text_open {
                    self.pending_text_scroll
                        .set(Some(edit_line.saturating_sub(1)));
                }
            }
            return;
        }
        let Some(edit) = self.source_edit.as_mut() else {
            return;
        };
        if !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.' || c == '-')
        {
            let edit_line = edit.line;
            let mut buf = edit.typing.take().unwrap_or_default();
            buf.push_str(text);
            edit.current_literal = buf.clone();
            edit.typing = Some(buf);
            edit.steps = 0;
            let preview_text = edit.preview_text();
            self.text_buffer = preview_text.clone();
            self.refresh_source_preview(&preview_text);
            if self.text_open {
                self.pending_text_scroll
                    .set(Some(edit_line.saturating_sub(1)));
            }
        }
    }

    /// Handle a key meant for the document text.
    ///
    /// A small editor on purpose for Program mode; Rust DSL edit mode supports
    /// full UTF-8 multi-line cursor navigation, selection, auto-indent, clipboard,
    /// and `Ctrl+Enter` hot reload.
    pub(super) fn text_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.source_edit.is_some() || self.rust_scrub.is_some() {
            self.source_literal_key(event, cx);
            return;
        }
        if self.source_mode == crate::session::builtin::SourceMode::Rust
            && self.rust_editing
            && self.rust_key_down(event, cx)
        {
            cx.stop_propagation();
            return;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = &event.keystroke.modifiers;
        if key == "enter" || key == "return" {
            if modifiers.control {
                let text = self.text_buffer.clone();
                let _ = self.call("doc.load_text", json!({ "text": text }), cx);
            } else {
                self.text_buffer.push('\n');
                self.text_dirty = true;
            }
            cx.notify();
            return;
        }
        if key == "backspace" {
            self.text_buffer.pop();
            self.text_dirty = true;
            cx.notify();
            return;
        }
        let typed = event.keystroke.key_char.as_deref().unwrap_or_default();
        if typed.is_empty() || typed.chars().any(char::is_control) {
            return;
        }
        self.text_buffer.push_str(typed);
        self.text_dirty = true;
        cx.notify();
    }
}

fn clamp_utf8_boundary(source: &str, offset: usize) -> usize {
    let mut pos = offset.min(source.len());
    while pos > 0 && !source.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

fn rust_line_ranges(source: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut start = 0usize;
    for part in source.split('\n') {
        let trimmed = part.strip_suffix('\r').unwrap_or(part);
        ranges.push((start, start + trimmed.len()));
        start += part.len() + 1;
    }
    ranges
}

fn byte_to_line_col(source: &str, offset: usize) -> (usize, usize) {
    let clamped = clamp_utf8_boundary(source, offset);
    let ranges = rust_line_ranges(source);
    for (idx, (start, end)) in ranges.iter().enumerate() {
        if clamped <= *end {
            let col = source[*start..clamped].chars().count();
            return (idx + 1, col);
        }
    }
    let last_idx = ranges.len().saturating_sub(1);
    let (start, end) = ranges.get(last_idx).copied().unwrap_or((0, 0));
    (last_idx + 1, source[start..end].chars().count())
}

fn line_col_to_byte(source: &str, line: usize, col_chars: usize) -> usize {
    let ranges = rust_line_ranges(source);
    let idx = line.saturating_sub(1).min(ranges.len().saturating_sub(1));
    let (start, end) = ranges.get(idx).copied().unwrap_or((0, 0));
    source[start..end]
        .char_indices()
        .nth(col_chars)
        .map(|(rel, _)| start + rel)
        .unwrap_or(end)
}

/// Map a `cadio_design::DslTokenKind` strictly to a theme `Tokens` color field.
pub fn rust_token_color(t: &Tokens, kind: cadio_design::DslTokenKind) -> Rgba {
    use cadio_design::DslTokenKind;
    match kind {
        DslTokenKind::Keyword => t.accent,
        DslTokenKind::TypeOrBuilder => t.accent_ink,
        DslTokenKind::Number => t.warning,
        DslTokenKind::String => t.ok,
        DslTokenKind::Comment => t.muted,
        DslTokenKind::Operator => t.dim,
        DslTokenKind::Identifier | DslTokenKind::Whitespace => t.ink,
    }
}

fn push_highlighted_rust_slices(
    mut container: Div,
    source: &str,
    tokens: &[cadio_design::DslToken],
    range_start: usize,
    range_end: usize,
    t: &Tokens,
) -> Div {
    if range_start >= range_end || range_end > source.len() {
        return container;
    }
    let first = tokens.partition_point(|tok| tok.end <= range_start);
    for tok in &tokens[first..] {
        if tok.start >= range_end {
            break;
        }
        let s = tok.start.max(range_start);
        let e = tok.end.min(range_end);
        if s < e {
            container = container.child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_color(rust_token_color(t, tok.kind))
                    .child(source[s..e].to_owned()),
            );
        }
    }
    container
}

#[allow(clippy::too_many_arguments)]
fn render_editable_rust_line(
    t: &Tokens,
    source: &str,
    tokens: &[cadio_design::DslToken],
    line_start: usize,
    line_end: usize,
    cursor: usize,
    selection: Option<(usize, usize)>,
    is_err: bool,
) -> gpui_kit::AnyElement {
    let line_has_cursor = cursor >= line_start && cursor <= line_end;
    let caret = || {
        div()
            .id("source-rust-cursor")
            .flex_none()
            .w(px(1.5))
            .h(px(t.text_caption + 3.))
            .bg(t.accent)
    };
    let mut row = div()
        .flex()
        .flex_none()
        .flex_row()
        .items_center()
        .whitespace_nowrap()
        .text_size(px(t.text_caption));

    let first = tokens.partition_point(|tok| tok.end <= line_start);
    let mut pushed_any = false;
    for tok in &tokens[first..] {
        if tok.start >= line_end {
            break;
        }
        let s = tok.start.max(line_start);
        let e = tok.end.min(line_end);
        if s >= e {
            continue;
        }
        let mut splits = [s, 0, 0, 0, e];
        let mut len = 1usize;
        if let Some((ss, se)) = selection {
            if ss > s && ss < e {
                splits[len] = ss;
                len += 1;
            }
            if se > s && se < e && se != ss {
                splits[len] = se;
                len += 1;
            }
        }
        if line_has_cursor && cursor > s && cursor < e && !splits[..len].contains(&cursor) {
            splits[len] = cursor;
            len += 1;
        }
        splits[len] = e;
        len += 1;
        splits[..len].sort_unstable();

        for win in splits[..len].windows(2) {
            let sub_s = win[0];
            let sub_e = win[1];
            if sub_s >= sub_e {
                continue;
            }
            if line_has_cursor && cursor == sub_s {
                row = row.child(caret());
            }
            let selected = selection.is_some_and(|(ss, se)| sub_s >= ss && sub_e <= se);
            let color = if is_err {
                t.axis_x
            } else {
                rust_token_color(t, tok.kind)
            };
            let mut span = div()
                .flex_none()
                .whitespace_nowrap()
                .text_color(color)
                .child(source[sub_s..sub_e].to_owned());
            if selected {
                span = span.bg(t.accent_soft);
            }
            row = row.child(span);
            pushed_any = true;
        }
    }

    if line_has_cursor && cursor == line_end {
        row = row.child(caret());
    } else if !pushed_any {
        let empty_selected = selection.is_some_and(|(ss, se)| ss <= line_start && se > line_end);
        if empty_selected {
            row = row.child(
                div()
                    .flex_none()
                    .w(px(4.))
                    .h(px(t.text_caption + 3.))
                    .bg(t.accent_soft),
            );
        } else {
            row = row.child(div().flex_none().child(""));
        }
    }

    row.into_any_element()
}

impl Shell {
    /// Whether the inline multi-line Rust DSL editor is currently active.
    pub fn rust_editing(&self) -> bool {
        self.rust_editing
    }

    /// Current text buffer held by the inline multi-line Rust DSL editor.
    pub fn rust_edit_buffer(&self) -> &str {
        &self.rust_edit_buffer
    }

    /// Current UTF-8 char-boundary byte offset of the Rust DSL editor cursor.
    pub fn rust_cursor(&self) -> usize {
        self.rust_cursor
    }

    /// Current optional UTF-8 selection anchor byte offset in the Rust DSL editor.
    pub fn rust_anchor(&self) -> Option<usize> {
        self.rust_anchor
    }

    /// Active sorted selection range `(start, end)` in `rust_edit_buffer`, if non-empty.
    pub fn rust_selection(&self) -> Option<(usize, usize)> {
        self.rust_anchor
            .map(|anchor| (anchor.min(self.rust_cursor), anchor.max(self.rust_cursor)))
            .filter(|(start, end)| start < end)
    }

    /// Current 1-based line and 0-based character column of the Rust DSL editor cursor.
    pub fn rust_cursor_line_col(&self) -> (usize, usize) {
        byte_to_line_col(&self.rust_edit_buffer, self.rust_cursor)
    }

    /// Position the Rust DSL editor cursor at a 1-based line and 0-based character column.
    pub fn set_rust_cursor_line_col(&mut self, line: usize, col: usize, extend: bool) {
        let offset = line_col_to_byte(&self.rust_edit_buffer, line, col);
        self.set_rust_cursor_at(offset, extend);
    }

    /// Color mapped from a `cadio_design::DslTokenKind` strictly via `Tokens`.
    pub fn rust_token_color(t: &Tokens, kind: cadio_design::DslTokenKind) -> Rgba {
        rust_token_color(t, kind)
    }

    pub(super) fn clamp_rust_cursor(&mut self) {
        self.rust_cursor = clamp_utf8_boundary(&self.rust_edit_buffer, self.rust_cursor);
        if let Some(anchor) = self.rust_anchor {
            self.rust_anchor = Some(clamp_utf8_boundary(&self.rust_edit_buffer, anchor));
        }
    }

    pub(super) fn set_rust_cursor_at(&mut self, byte_offset: usize, extend: bool) {
        let target = clamp_utf8_boundary(&self.rust_edit_buffer, byte_offset);
        if extend {
            if self.rust_anchor.is_none() {
                self.rust_anchor = Some(self.rust_cursor);
            }
        } else {
            self.rust_anchor = None;
        }
        self.rust_cursor = target;
        self.rust_desired_col = None;
    }

    pub(super) fn rust_move_left(&mut self, extend: bool) {
        self.clamp_rust_cursor();
        if !extend && let Some((start, _)) = self.rust_selection() {
            self.rust_cursor = start;
            self.rust_anchor = None;
            self.rust_desired_col = None;
            return;
        }
        if extend && self.rust_anchor.is_none() {
            self.rust_anchor = Some(self.rust_cursor);
        } else if !extend {
            self.rust_anchor = None;
        }
        if self.rust_cursor > 0 {
            self.rust_cursor = self.rust_edit_buffer[..self.rust_cursor]
                .char_indices()
                .next_back()
                .map(|(idx, _)| idx)
                .unwrap_or(0);
        }
        self.rust_desired_col = None;
    }

    pub(super) fn rust_move_right(&mut self, extend: bool) {
        self.clamp_rust_cursor();
        if !extend && let Some((_, end)) = self.rust_selection() {
            self.rust_cursor = end;
            self.rust_anchor = None;
            self.rust_desired_col = None;
            return;
        }
        if extend && self.rust_anchor.is_none() {
            self.rust_anchor = Some(self.rust_cursor);
        } else if !extend {
            self.rust_anchor = None;
        }
        if let Some(ch) = self.rust_edit_buffer[self.rust_cursor..].chars().next() {
            self.rust_cursor += ch.len_utf8();
        }
        self.rust_desired_col = None;
    }

    pub(super) fn rust_move_home(&mut self, extend: bool) {
        self.clamp_rust_cursor();
        let (line, _) = byte_to_line_col(&self.rust_edit_buffer, self.rust_cursor);
        let start = line_col_to_byte(&self.rust_edit_buffer, line, 0);
        self.set_rust_cursor_at(start, extend);
    }

    pub(super) fn rust_move_end(&mut self, extend: bool) {
        self.clamp_rust_cursor();
        let (line, _) = byte_to_line_col(&self.rust_edit_buffer, self.rust_cursor);
        let end = line_col_to_byte(&self.rust_edit_buffer, line, usize::MAX);
        self.set_rust_cursor_at(end, extend);
    }

    pub(super) fn rust_move_up(&mut self, extend: bool) {
        self.clamp_rust_cursor();
        let (line, col) = byte_to_line_col(&self.rust_edit_buffer, self.rust_cursor);
        let desired = self.rust_desired_col.unwrap_or(col);
        if extend && self.rust_anchor.is_none() {
            self.rust_anchor = Some(self.rust_cursor);
        } else if !extend {
            self.rust_anchor = None;
        }
        if line > 1 {
            self.rust_cursor = line_col_to_byte(&self.rust_edit_buffer, line - 1, desired);
        } else {
            self.rust_cursor = 0;
        }
        self.rust_desired_col = Some(desired);
    }

    pub(super) fn rust_move_down(&mut self, extend: bool) {
        self.clamp_rust_cursor();
        let total_lines = rust_line_ranges(&self.rust_edit_buffer).len();
        let (line, col) = byte_to_line_col(&self.rust_edit_buffer, self.rust_cursor);
        let desired = self.rust_desired_col.unwrap_or(col);
        if extend && self.rust_anchor.is_none() {
            self.rust_anchor = Some(self.rust_cursor);
        } else if !extend {
            self.rust_anchor = None;
        }
        if line < total_lines {
            self.rust_cursor = line_col_to_byte(&self.rust_edit_buffer, line + 1, desired);
        } else {
            self.rust_cursor = self.rust_edit_buffer.len();
        }
        self.rust_desired_col = Some(desired);
    }

    pub(super) fn rust_select_all(&mut self) {
        self.rust_anchor = Some(0);
        self.rust_cursor = self.rust_edit_buffer.len();
        self.rust_desired_col = None;
    }

    pub(super) fn rust_insert_str(&mut self, text: &str) {
        self.clamp_rust_cursor();
        if let Some((start, end)) = self.rust_selection() {
            self.rust_edit_buffer.replace_range(start..end, text);
            self.rust_cursor = start + text.len();
        } else {
            self.rust_edit_buffer.insert_str(self.rust_cursor, text);
            self.rust_cursor += text.len();
        }
        self.rust_anchor = None;
        self.rust_desired_col = None;
    }

    pub(super) fn rust_insert_newline(&mut self) {
        self.clamp_rust_cursor();
        if let Some((start, end)) = self.rust_selection() {
            self.rust_edit_buffer.replace_range(start..end, "");
            self.rust_cursor = start;
            self.rust_anchor = None;
        }
        let (line, _) = byte_to_line_col(&self.rust_edit_buffer, self.rust_cursor);
        let line_start = line_col_to_byte(&self.rust_edit_buffer, line, 0);
        let indent: String = self.rust_edit_buffer[line_start..self.rust_cursor]
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .collect();
        let inserted = format!("\n{indent}");
        self.rust_insert_str(&inserted);
    }

    pub(super) fn rust_insert_tab(&mut self) {
        self.rust_insert_str("    ");
    }

    pub(super) fn rust_backspace(&mut self) {
        self.clamp_rust_cursor();
        if let Some((start, end)) = self.rust_selection() {
            self.rust_edit_buffer.replace_range(start..end, "");
            self.rust_cursor = start;
            self.rust_anchor = None;
            self.rust_desired_col = None;
            return;
        }
        if self.rust_cursor > 0 {
            let prev = self.rust_edit_buffer[..self.rust_cursor]
                .char_indices()
                .next_back()
                .map(|(idx, _)| idx)
                .unwrap_or(0);
            self.rust_edit_buffer
                .replace_range(prev..self.rust_cursor, "");
            self.rust_cursor = prev;
        }
        self.rust_anchor = None;
        self.rust_desired_col = None;
    }

    pub(super) fn rust_delete(&mut self) {
        self.clamp_rust_cursor();
        if let Some((start, end)) = self.rust_selection() {
            self.rust_edit_buffer.replace_range(start..end, "");
            self.rust_cursor = start;
            self.rust_anchor = None;
            self.rust_desired_col = None;
            return;
        }
        if let Some(ch) = self.rust_edit_buffer[self.rust_cursor..].chars().next() {
            let next = self.rust_cursor + ch.len_utf8();
            self.rust_edit_buffer
                .replace_range(self.rust_cursor..next, "");
        }
        self.rust_anchor = None;
        self.rust_desired_col = None;
    }

    pub(super) fn rust_copy_selection(&self, cx: &mut Context<Self>) -> bool {
        let Some((start, end)) = self.rust_selection() else {
            return false;
        };
        let slice = self.rust_edit_buffer[start..end].to_owned();
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(slice));
        true
    }

    pub(super) fn rust_cut_selection(&mut self, cx: &mut Context<Self>) -> bool {
        self.clamp_rust_cursor();
        let Some((start, end)) = self.rust_selection() else {
            return false;
        };
        let slice = self.rust_edit_buffer[start..end].to_owned();
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(slice));
        self.rust_edit_buffer.replace_range(start..end, "");
        self.rust_cursor = start;
        self.rust_anchor = None;
        self.rust_desired_col = None;
        true
    }

    pub(super) fn rust_paste_clipboard(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return false;
        };
        let normalized = text.replace("\r\n", "\n");
        self.rust_insert_str(&normalized);
        true
    }

    /// Handle a keystroke in the multi-line Rust DSL editor. Returns `true` when consumed.
    pub(super) fn rust_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let key = event.keystroke.key.as_str();
        let modifiers = &event.keystroke.modifiers;
        let ctrl = modifiers.control || modifiers.platform;
        match (key, ctrl) {
            ("enter" | "return", true) => {
                let source = self.rust_edit_buffer.clone();
                let _ = self.call("doc.apply_rust_dsl", json!({ "source": source }), cx);
                cx.notify();
                return true;
            }
            ("enter" | "return", false) if !modifiers.alt => {
                self.rust_insert_newline();
                cx.notify();
                return true;
            }
            ("escape", _) => {
                self.rust_editing = false;
                self.rust_edit_error = None;
                self.rust_anchor = None;
                self.rust_desired_col = None;
                cx.notify();
                return true;
            }
            ("tab", false) if !modifiers.alt => {
                self.rust_insert_tab();
                cx.notify();
                return true;
            }
            ("backspace", _) => {
                self.rust_backspace();
                cx.notify();
                return true;
            }
            ("delete", _) => {
                self.rust_delete();
                cx.notify();
                return true;
            }
            ("left" | "arrowleft", false) if !modifiers.alt => {
                self.rust_move_left(modifiers.shift);
                cx.notify();
                return true;
            }
            ("right" | "arrowright", false) if !modifiers.alt => {
                self.rust_move_right(modifiers.shift);
                cx.notify();
                return true;
            }
            ("up" | "arrowup", false) if !modifiers.alt => {
                self.rust_move_up(modifiers.shift);
                cx.notify();
                return true;
            }
            ("down" | "arrowdown", false) if !modifiers.alt => {
                self.rust_move_down(modifiers.shift);
                cx.notify();
                return true;
            }
            ("home", true) if !modifiers.alt => {
                self.set_rust_cursor_at(0, modifiers.shift);
                cx.notify();
                return true;
            }
            ("home", false) if !modifiers.alt => {
                self.rust_move_home(modifiers.shift);
                cx.notify();
                return true;
            }
            ("end", true) if !modifiers.alt => {
                self.set_rust_cursor_at(self.rust_edit_buffer.len(), modifiers.shift);
                cx.notify();
                return true;
            }
            ("end", false) if !modifiers.alt => {
                self.rust_move_end(modifiers.shift);
                cx.notify();
                return true;
            }
            ("a", true) if !modifiers.alt => {
                self.rust_select_all();
                cx.notify();
                return true;
            }
            ("c", true) if !modifiers.alt => {
                let _ = self.rust_copy_selection(cx);
                cx.notify();
                return true;
            }
            ("x", true) if !modifiers.alt => {
                let _ = self.rust_cut_selection(cx);
                cx.notify();
                return true;
            }
            ("v", true) if !modifiers.alt => {
                let _ = self.rust_paste_clipboard(cx);
                cx.notify();
                return true;
            }
            _ => {}
        }
        let typed = event.keystroke.key_char.as_deref().unwrap_or_default();
        if !typed.is_empty() && !typed.chars().any(char::is_control) && !ctrl && !modifiers.alt {
            self.rust_insert_str(typed);
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn click_rust_line(
        &mut self,
        line_num: usize,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        if !self.rust_editing {
            return;
        }
        let handle_name = format!("source:rust:line:{line_num}");
        let col = if let Some(row) = crate::handles::snapshot(cx)
            .into_iter()
            .find(|h| h.name == handle_name)
        {
            // `source_line_row` places a 2 px rail + 4 px gap + 18 px gutter + 4 px gap = 28 px before content.
            const GUTTER_OFFSET_PX: f32 = 28.0;
            let t = crate::theme::tokens(self.dark);
            let char_advance = (t.text_caption * 0.58).max(1.0);
            let click_x = f32::from(event.position.x);
            let text_left = row.x + GUTTER_OFFSET_PX;
            let right_edge = row.x + row.width - 4.0;
            if click_x <= text_left {
                0
            } else if click_x >= right_edge {
                usize::MAX
            } else {
                ((click_x - text_left) / char_advance).round() as usize
            }
        } else {
            0
        };
        self.set_rust_cursor_line_col(line_num, col, event.modifiers.shift);
    }
}

fn push_text_slices(mut container: Div, slice: &str, wrap: bool) -> Div {
    if wrap {
        for chunk in slice.split_inclusive([',', '(', '[']) {
            container = container.child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .child(chunk.to_owned()),
            );
        }
        container
    } else {
        container.child(
            div()
                .flex_none()
                .whitespace_nowrap()
                .child(slice.to_owned()),
        )
    }
}

struct SourceLineSpec<'a> {
    prefix: &'a str,
    line_num: usize,
    is_selected: bool,
    is_hovered: bool,
    wrap: bool,
}

impl Shell {
    /// Render a single source line row with gutter, hover link, and selection highlight.
    fn source_line_row(
        &self,
        t: &Tokens,
        spec: SourceLineSpec<'_>,
        content: gpui_kit::AnyElement,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let SourceLineSpec {
            prefix,
            line_num,
            is_selected,
            is_hovered,
            wrap,
        } = spec;
        let mut row = div()
            .id((
                if prefix == "source:rust:line" {
                    "rust-line-row"
                } else {
                    "text-line-row"
                },
                line_num,
            ))
            .flex()
            .flex_none()
            .gap(px(4.))
            .pr_2()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    let _ = this.apply_source_hover_line(Some(line_num));
                } else if this.source_hover_line == Some(line_num) {
                    let _ = this.apply_source_hover_line(None);
                }
                cx.notify();
            }));
        if prefix == "source:rust:line" && self.rust_editing {
            row = row.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.click_rust_line(line_num, event, cx);
                    window.focus(&this.focus, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        }
        if wrap {
            row = row.min_h(px(t.row_height)).py(px(1.));
        } else {
            row = row.items_center().h(px(t.row_height));
        }
        if is_selected {
            row = row.bg(t.accent_soft);
        } else if is_hovered {
            row = row.bg(t.hover);
        }
        let mut rail = div().w(px(2.)).flex_none();
        if !wrap {
            rail = rail.h_full();
        }
        if is_selected {
            rail = rail.bg(t.accent);
        } else if is_hovered {
            rail = rail.bg(t.dim);
        }
        row = row
            .child(rail)
            .child(
                div()
                    .w(px(18.))
                    .h(px(t.row_height))
                    .flex()
                    .items_center()
                    .justify_end()
                    .flex_none()
                    .text_size(px(t.text_caption))
                    .text_color(if is_selected { t.accent_ink } else { t.muted })
                    .child(line_num.to_string()),
            )
            .child(content);
        named(format!("{prefix}:{line_num}"), row).flex_none()
    }

    /// Render a single scrubbable numeric literal pill shared by Program and Rust DSL views.
    fn source_literal_pill(
        &self,
        t: &Tokens,
        handle_name: String,
        prog_line: usize,
        prog_tok: SourceLiteralToken,
        fallback_literal: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let prog_nth = prog_tok.nth;
        let active_edit = self
            .source_edit
            .as_ref()
            .filter(|edit| edit.line == prog_line && edit.nth == prog_nth);
        let is_editing = active_edit.is_some();
        let pill_text = active_edit
            .map(SourceLiteralEdit::display_text)
            .unwrap_or(fallback_literal);
        let refused_edit = is_editing
            && matches!(
                self.task_preview.state,
                super::task_preview::TaskPreviewState::Refused { .. }
            );
        named(
            handle_name,
            div()
                .px(px(4.))
                .rounded(px(t.radius_chip))
                .bg(if is_editing { t.accent_soft } else { t.chip })
                .border_1()
                .border_color(if refused_edit {
                    t.axis_x
                } else if is_editing {
                    t.accent
                } else {
                    t.rule
                })
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if refused_edit {
                    t.axis_x
                } else if is_editing {
                    t.accent_ink
                } else {
                    t.ink
                })
                .cursor_ew_resize()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event, window, cx| {
                        this.begin_source_literal_edit(
                            prog_line,
                            prog_nth,
                            prog_tok.clone(),
                            event,
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                )
                .child(pill_text),
        )
        .flex_none()
    }

    /// Render a single scrubbable numeric literal pill for an authored Rust AST binding.
    fn rust_ast_literal_pill(
        &self,
        t: &Tokens,
        handle_name: String,
        target: RustLiteralTarget,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let line_num = target.line;
        let rust_nth = target.nth;
        let active_scrub = self
            .rust_scrub
            .as_ref()
            .filter(|edit| edit.line == line_num && edit.nth == rust_nth);
        let is_editing = active_scrub.is_some();
        let pill_text = active_scrub
            .map(|edit| {
                if edit.typing.is_some() {
                    format!("{}|", edit.current_literal)
                } else {
                    edit.current_literal.clone()
                }
            })
            .unwrap_or_else(|| target.literal.clone());
        let refused_edit = is_editing
            && matches!(
                self.task_preview.state,
                super::task_preview::TaskPreviewState::Refused { .. }
            );
        let click_target = RustLiteralTarget {
            literal: pill_text.trim_end_matches('|').to_owned(),
            ..target
        };
        named(
            handle_name,
            div()
                .px(px(4.))
                .rounded(px(t.radius_chip))
                .bg(if is_editing { t.accent_soft } else { t.chip })
                .border_1()
                .border_color(if refused_edit {
                    t.axis_x
                } else if is_editing {
                    t.accent
                } else {
                    t.rule
                })
                .text_size(px(t.text_caption))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if refused_edit {
                    t.axis_x
                } else if is_editing {
                    t.accent_ink
                } else {
                    t.ink
                })
                .cursor_ew_resize()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event, window, cx| {
                        this.begin_rust_literal_edit(click_target.clone(), event, window, cx);
                        cx.stop_propagation();
                    }),
                )
                .child(pill_text),
        )
        .flex_none()
    }

    /// Render a read-only `FormulaLocked` (`= <expr>`) or `LoopLocked` (`loop L<line>`) pill.
    fn rust_lock_pill(
        &self,
        t: &Tokens,
        handle_name: String,
        line_num: usize,
        lock: AuthoredLockBadge,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let label = lock.label.clone();
        let error_message = lock.error_message;
        named_command(
            handle_name.clone(),
            "ui.jump_source_line",
            json!({ "line": line_num }),
            div()
                .id(handle_name)
                .flex_none()
                .ml(px(2.))
                .px(px(4.))
                .rounded(px(t.radius_chip))
                .bg(t.status)
                .border_1()
                .border_color(t.warning)
                .text_size(px(t.text_micro))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.warning)
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|style| style.bg(t.hover))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        this.locked_badge_drag = Some(LockedBadgeDrag {
                            start_x: f32::from(event.position.x),
                            message: error_message.clone(),
                            line: line_num,
                            moved: false,
                        });
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(label),
        )
        .flex_none()
    }

    fn parse_rust_error_line(error: Option<&str>) -> Option<usize> {
        let err = error?;
        let after = err.split("line ").nth(1)?;
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        digits.parse::<usize>().ok()
    }

    fn rust_lines_list(&self) -> Stateful<Div> {
        div()
            .id("text-lines")
            .track_scroll(&self.text_scroll)
            .flex()
            .flex_col()
            .items_start()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .overflow_x_scroll()
    }

    fn render_rust_dsl_lines(
        &self,
        t: &Tokens,
        display_source: &str,
        metas: &[SourceLineMeta],
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, String, Option<usize>, bool, bool) {
        if self.rust_editing {
            let err_line = Self::parse_rust_error_line(self.rust_edit_error.as_deref());
            let dsl_tokens = cadio_design::tokenize_rust_dsl(&self.rust_edit_buffer);
            let cursor = clamp_utf8_boundary(&self.rust_edit_buffer, self.rust_cursor);
            let selection = self.rust_selection();
            let mut list = self.rust_lines_list().on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    let end = this.rust_edit_buffer.len();
                    this.set_rust_cursor_at(end, false);
                    window.focus(&this.focus, cx);
                    cx.notify();
                }),
            );
            let mut byte_cursor = 0usize;
            for (idx, raw_part) in self.rust_edit_buffer.split('\n').enumerate() {
                let line_num = idx + 1;
                let raw_line = raw_part.strip_suffix('\r').unwrap_or(raw_part);
                let line_byte_start = byte_cursor;
                let line_byte_end = line_byte_start + raw_line.len();
                byte_cursor += raw_part.len() + 1;
                let line_has_cursor = cursor >= line_byte_start && cursor <= line_byte_end;
                let is_err = err_line == Some(line_num);
                let content = render_editable_rust_line(
                    t,
                    &self.rust_edit_buffer,
                    &dsl_tokens,
                    line_byte_start,
                    line_byte_end,
                    cursor,
                    selection,
                    is_err,
                );
                list = list.child(self.source_line_row(
                    t,
                    SourceLineSpec {
                        prefix: "source:rust:line",
                        line_num,
                        is_selected: is_err
                            || line_has_cursor
                            || self.rust_jump_line == Some(line_num),
                        is_hovered: self.source_hover_line == Some(line_num),
                        wrap: false,
                    },
                    content,
                    cx,
                ));
            }
            let wrapped = crate::handles::pane("source:rust:edit", list);
            return (wrapped, self.rust_edit_buffer.clone(), Some(0), false, true);
        }

        if let Some(authored) = self.session.authored_rust_source() {
            let authored_owned = authored.to_owned();
            let dsl_tokens = cadio_design::tokenize_rust_dsl(authored);
            let linked_lines = self.linked_authored_rust_lines();
            let mut list = self.rust_lines_list();

            let mut byte_cursor = 0usize;
            for (index, raw_slice) in authored.split_inclusive('\n').enumerate() {
                let line_byte_start = byte_cursor;
                byte_cursor += raw_slice.len();
                let raw_line = raw_slice.trim_end_matches(['\r', '\n']);
                let line_byte_end = line_byte_start + raw_line.len();
                let line_num = index + 1;
                let is_selected =
                    linked_lines.contains(&line_num) || self.rust_jump_line == Some(line_num);
                let is_hovered = self.source_hover_line == Some(line_num);

                let (writable, locked) = self.authored_rust_line_items(authored, line_num);
                let has_pills = !writable.is_empty() || !locked.is_empty();
                let content = if has_pills {
                    let mut spans = div()
                        .flex()
                        .flex_none()
                        .flex_row()
                        .items_center()
                        .whitespace_nowrap()
                        .text_size(px(t.text_caption))
                        .text_color(t.ink);
                    if !writable.is_empty() {
                        let mut cursor = 0usize;
                        for (rust_nth, tok) in writable.iter().enumerate() {
                            let rel_start = tok.byte_start.saturating_sub(line_byte_start);
                            let rel_end = tok
                                .byte_end
                                .saturating_sub(line_byte_start)
                                .min(raw_line.len());
                            if rel_start > cursor && rel_start <= raw_line.len() {
                                spans = push_highlighted_rust_slices(
                                    spans,
                                    authored,
                                    &dsl_tokens,
                                    line_byte_start + cursor,
                                    line_byte_start + rel_start,
                                    t,
                                );
                            }
                            let lit_slice = authored
                                .get(tok.byte_start..tok.byte_end)
                                .unwrap_or("")
                                .to_owned();
                            spans = spans.child(self.rust_ast_literal_pill(
                                t,
                                format!("source:rust:literal:{line_num}:{rust_nth}"),
                                RustLiteralTarget {
                                    line: line_num,
                                    nth: rust_nth,
                                    ownership: tok.ownership.clone(),
                                    literal: lit_slice,
                                    authored_source: authored_owned.clone(),
                                },
                                cx,
                            ));
                            cursor = rel_end;
                        }
                        if cursor < raw_line.len() {
                            spans = push_highlighted_rust_slices(
                                spans,
                                authored,
                                &dsl_tokens,
                                line_byte_start + cursor,
                                line_byte_end,
                                t,
                            );
                        }
                    } else {
                        spans = push_highlighted_rust_slices(
                            spans,
                            authored,
                            &dsl_tokens,
                            line_byte_start,
                            line_byte_end,
                            t,
                        );
                    }
                    for (lock_nth, lock) in locked.into_iter().enumerate() {
                        spans = spans.child(self.rust_lock_pill(
                            t,
                            format!("source:rust:lock:{line_num}:{lock_nth}"),
                            line_num,
                            lock,
                            cx,
                        ));
                    }
                    spans.into_any_element()
                } else {
                    let line_div = div()
                        .flex()
                        .flex_none()
                        .flex_row()
                        .items_center()
                        .whitespace_nowrap()
                        .text_size(px(t.text_caption));
                    push_highlighted_rust_slices(
                        line_div,
                        authored,
                        &dsl_tokens,
                        line_byte_start,
                        line_byte_end,
                        t,
                    )
                    .into_any_element()
                };

                list = list.child(self.source_line_row(
                    t,
                    SourceLineSpec {
                        prefix: "source:rust:line",
                        line_num,
                        is_selected,
                        is_hovered,
                        wrap: false,
                    },
                    content,
                    cx,
                ));
            }
            let display_rust = self
                .rust_scrub
                .as_ref()
                .map(|scrub| scrub.current_rust_source.clone())
                .unwrap_or(authored_owned);
            return (
                crate::handles::pane("source:rust", list),
                display_rust,
                Some(0),
                false,
                true,
            );
        }

        let (rust_source, lifted, project_backed) = self.rust_source_snapshot(display_source);
        let dsl_tokens = cadio_design::tokenize_rust_dsl(&rust_source);
        let unlifted_count = lifted.as_ref().map(|item| item.unlifted.len());
        let highlighted_lines = if let Some(lifted_ref) = &lifted {
            self.linked_rust_lines(lifted_ref)
        } else {
            self.linked_open_project_lines(&rust_source)
        };
        let program_metas: Vec<&SourceLineMeta> =
            metas.iter().filter(|meta| meta.command.is_some()).collect();

        let mut list = self.rust_lines_list();

        let mut byte_cursor = 0usize;
        for (index, raw_slice) in rust_source.split_inclusive('\n').enumerate() {
            let line_byte_start = byte_cursor;
            byte_cursor += raw_slice.len();
            let raw_line = raw_slice.trim_end_matches(['\r', '\n']);
            let line_byte_end = line_byte_start + raw_line.len();
            let line_num = index + 1;
            let is_selected =
                highlighted_lines.contains(&line_num) || self.rust_jump_line == Some(line_num);
            let is_hovered = self.source_hover_line == Some(line_num);

            let line_lits: Vec<&cadio_design::LiftedLiteralLink> = lifted
                .as_ref()
                .map(|item| {
                    item.literal_links
                        .iter()
                        .filter(|lit| lit.line == line_num)
                        .collect()
                })
                .unwrap_or_default();

            let has_pills = !line_lits.is_empty();
            let content = if has_pills {
                let mut spans = div()
                    .flex()
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .whitespace_nowrap()
                    .text_size(px(t.text_caption))
                    .text_color(t.ink);
                let mut cursor = 0usize;
                for (rust_nth, lit) in line_lits.iter().enumerate() {
                    let rel_start = lit.byte_start.saturating_sub(line_byte_start);
                    let rel_end = lit
                        .byte_end
                        .saturating_sub(line_byte_start)
                        .min(raw_line.len());
                    if rel_start > cursor && rel_start <= raw_line.len() {
                        spans = push_highlighted_rust_slices(
                            spans,
                            &rust_source,
                            &dsl_tokens,
                            line_byte_start + cursor,
                            line_byte_start + rel_start,
                            t,
                        );
                    }
                    let target = program_metas.get(lit.record_index).and_then(|pm| {
                        pm.literals
                            .iter()
                            .find(|tok| tok.key.as_deref() == Some(lit.json_key.as_str()))
                            .map(|tok| (pm.line, tok.clone()))
                    });
                    if let Some((prog_line, prog_tok)) = target {
                        spans = spans.child(self.source_literal_pill(
                            t,
                            format!("source:rust:literal:{line_num}:{rust_nth}"),
                            prog_line,
                            prog_tok,
                            lit.literal.clone(),
                            cx,
                        ));
                    } else {
                        spans = spans.child(
                            div()
                                .flex_none()
                                .whitespace_nowrap()
                                .text_color(rust_token_color(t, cadio_design::DslTokenKind::Number))
                                .child(lit.literal.clone()),
                        );
                    }
                    cursor = rel_end;
                }
                if cursor < raw_line.len() {
                    spans = push_highlighted_rust_slices(
                        spans,
                        &rust_source,
                        &dsl_tokens,
                        line_byte_start + cursor,
                        line_byte_end,
                        t,
                    );
                }
                spans.into_any_element()
            } else {
                let line_div = div()
                    .flex()
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .whitespace_nowrap()
                    .text_size(px(t.text_caption));
                push_highlighted_rust_slices(
                    line_div,
                    &rust_source,
                    &dsl_tokens,
                    line_byte_start,
                    line_byte_end,
                    t,
                )
                .into_any_element()
            };

            list = list.child(self.source_line_row(
                t,
                SourceLineSpec {
                    prefix: "source:rust:line",
                    line_num,
                    is_selected,
                    is_hovered,
                    wrap: false,
                },
                content,
                cx,
            ));
        }
        (
            crate::handles::pane("source:rust", list),
            rust_source,
            unlifted_count,
            project_backed,
            false,
        )
    }

    /// Standalone split `text:pane` beside the viewport.
    pub(super) fn text_pane(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        self.build_text_pane(t, true, cx).map(|built| built.pane)
    }

    /// Build `text:pane` either as a standalone split pane (`include_header == true`) or as the
    /// body inside the unified right inspector dock (`include_header == false`, returning the
    /// status chip and copy button for the shared dock header).
    pub(super) fn build_text_pane(
        &self,
        t: &Tokens,
        include_header: bool,
        cx: &mut Context<Self>,
    ) -> Option<BuiltTextPane> {
        if !self.text_open {
            return None;
        }
        let display_source = self
            .source_edit
            .as_ref()
            .map(|edit| edit.original_buffer.clone())
            .unwrap_or_else(|| self.text_buffer.clone());
        let metas = parse_source_lines(&display_source);
        let highlighted_lines = self.linked_text_lines(&metas);
        let preview_status = self.source_edit.as_ref().and_then(|_| {
            let (show, text, color) = self.task_preview_status_parts(t);
            show.then(|| {
                let is_refused = matches!(
                    self.task_preview.state,
                    super::task_preview::TaskPreviewState::Refused { .. }
                );
                named(
                    "source:preview_status",
                    div()
                        .id("source-preview-status")
                        .flex_none()
                        .px_2()
                        .py_1()
                        .border_t_1()
                        .border_color(if is_refused { t.axis_x } else { t.rule })
                        .bg(t.status)
                        .text_size(px(t.text_micro))
                        .line_height(px(t.text_micro + 4.))
                        .text_color(color)
                        .child(text),
                )
                .flex_none()
            })
        });

        if let Some(scroll_idx) = self.pending_text_scroll.get() {
            let prev_height = f32::from(self.text_scroll.bounds().size.height);
            if prev_height > 0.0 {
                if preview_status.is_some() {
                    let list_top = f32::from(self.text_scroll.bounds().origin.y);
                    let current_y = f32::from(self.text_scroll.offset().y);
                    let (row_top, row_bottom) = match self.text_scroll.bounds_for_item(scroll_idx) {
                        Some(item_bounds) => {
                            let vis_top = f32::from(item_bounds.origin.y) - list_top;
                            let vis_bottom = vis_top + f32::from(item_bounds.size.height);
                            (vis_top - current_y, vis_bottom - current_y)
                        }
                        None => (
                            scroll_idx as f32 * t.row_height,
                            (scroll_idx + 1) as f32 * t.row_height,
                        ),
                    };
                    let vis_top = row_top + current_y;
                    let vis_bottom = row_bottom + current_y;
                    // Reserve space for `source:preview_status`, because `text_scroll.bounds()`
                    // still holds the pre-scrub height until prepaint lays out the shrunk list.
                    let safe_bottom =
                        (prev_height - (t.row_height * 4.0).max(80.0)).max(t.row_height);
                    if vis_top < 0.0 {
                        self.text_scroll
                            .set_offset(gpui_kit::point(px(0.), px(-row_top)));
                    } else if vis_bottom > safe_bottom {
                        let desired_y = (-(row_bottom - safe_bottom)).max(-row_top);
                        self.text_scroll
                            .set_offset(gpui_kit::point(px(0.), px(desired_y)));
                    }
                } else {
                    self.text_scroll.scroll_to_item(scroll_idx);
                }
                self.pending_text_scroll.set(None);
            } else {
                self.text_scroll.set_offset(gpui_kit::point(
                    px(0.),
                    px(-((scroll_idx.saturating_sub(2)) as f32 * t.row_height)),
                ));
            }
        }

        let is_rust = self.source_mode == crate::session::builtin::SourceMode::Rust;
        let (lines, copy_rust, unlifted_count, project_backed, authored_active) = if is_rust {
            let (rust_lines, copy_src, unlifted, backed, authored) =
                self.render_rust_dsl_lines(t, &display_source, &metas, cx);
            (rust_lines, Some(copy_src), unlifted, backed, authored)
        } else {
            let mut prog_lines = div()
                .id("text-lines")
                .track_scroll(&self.text_scroll)
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll();
            if display_source.is_empty() {
                prog_lines = prog_lines.child(
                    div()
                        .flex_none()
                        .px_2()
                        .py_1()
                        .text_size(px(t.text_body))
                        .text_color(t.muted)
                        .child("box w: 20mm h: 30mm l: 10mm"),
                );
            } else {
                for (index, raw_line) in display_source.lines().enumerate() {
                    let line_num = index + 1;
                    let meta = metas.get(index);
                    let is_selected = highlighted_lines.contains(&line_num);
                    let is_hovered = self.source_hover_line == Some(line_num);

                    let wrap_constraints_row = meta.is_some_and(|m| {
                        m.command.as_deref() == Some("doc.set_constraints")
                            && !m.literals.is_empty()
                    });
                    let content = if let Some(meta) = meta
                        && !meta.literals.is_empty()
                    {
                        let mut spans = div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(t.text_caption))
                            .text_color(t.ink);
                        if wrap_constraints_row {
                            spans = spans.flex_wrap().gap_y(px(2.));
                        } else {
                            spans = spans.overflow_hidden().whitespace_nowrap();
                        }
                        let mut cursor = 0usize;
                        for tok in &meta.literals {
                            let rel_start = tok.byte_start.saturating_sub(meta.line_byte_start);
                            let rel_end = tok
                                .byte_end
                                .saturating_sub(meta.line_byte_start)
                                .min(raw_line.len());
                            if rel_start > cursor && rel_start <= raw_line.len() {
                                spans = push_text_slices(
                                    spans,
                                    &raw_line[cursor..rel_start],
                                    wrap_constraints_row,
                                );
                            }
                            let nth = tok.nth;
                            let literal = tok.literal.clone();
                            spans = spans.child(self.source_literal_pill(
                                t,
                                format!("source:literal:{line_num}:{nth}"),
                                line_num,
                                tok.clone(),
                                literal,
                                cx,
                            ));
                            cursor = rel_end;
                        }
                        if cursor < raw_line.len() {
                            spans =
                                push_text_slices(spans, &raw_line[cursor..], wrap_constraints_row);
                        }
                        spans.into_any_element()
                    } else {
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(t.text_body))
                            .text_color(if raw_line.starts_with('+') {
                                t.ink
                            } else {
                                t.dim
                            })
                            .child(raw_line.to_owned())
                            .into_any_element()
                    };

                    prog_lines = prog_lines.child(self.source_line_row(
                        t,
                        SourceLineSpec {
                            prefix: "source:line",
                            line_num,
                            is_selected,
                            is_hovered,
                            wrap: wrap_constraints_row,
                        },
                        content,
                        cx,
                    ));
                }
            }
            (prog_lines, None, None, false, false)
        };

        let rust_toolbar = is_rust.then(|| {
            let apply_source = copy_rust.clone().unwrap_or_default();
            let apply_params = json!({ "source": apply_source });
            let apply_click_params = apply_params.clone();
            let apply_btn = named_command(
                "source:rust:apply",
                "doc.apply_rust_dsl",
                apply_params,
                div()
                    .id("source-rust-apply")
                    .flex_none()
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(t.radius_chip))
                    .bg(t.accent_soft)
                    .border_1()
                    .border_color(t.accent)
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.accent_ink)
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call("doc.apply_rust_dsl", apply_click_params.clone(), cx);
                        cx.notify();
                    }))
                    .child("Apply"),
            )
            .flex_none();

            let mut right_actions = div().flex().flex_none().items_center().gap(px(4.));
            if self.rust_editing {
                right_actions = right_actions.child(
                    named_command(
                        "source:rust:cancel",
                        "ui.rust_edit",
                        json!({ "active": false }),
                        div()
                            .id("source-rust-cancel")
                            .flex_none()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(t.radius_chip))
                            .bg(t.chip)
                            .border_1()
                            .border_color(t.rule)
                            .text_size(px(t.text_micro))
                            .text_color(t.muted)
                            .whitespace_nowrap()
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.call("ui.rust_edit", json!({ "active": false }), cx);
                                cx.notify();
                            }))
                            .child("Cancel"),
                    )
                    .flex_none(),
                );
            } else {
                right_actions = right_actions.child(
                    named_command(
                        "source:rust:edit",
                        "ui.rust_edit",
                        json!({ "active": true }),
                        div()
                            .id("source-rust-edit-btn")
                            .flex_none()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(t.radius_chip))
                            .bg(t.chip)
                            .border_1()
                            .border_color(t.rule)
                            .text_size(px(t.text_micro))
                            .text_color(t.ink)
                            .whitespace_nowrap()
                            .cursor_pointer()
                            .hover(|style| style.bg(t.hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                let _ = this.call("ui.rust_edit", json!({ "active": true }), cx);
                                window.focus(&this.focus, cx);
                                cx.notify();
                            }))
                            .child("Edit"),
                    )
                    .flex_none(),
                );
            }
            right_actions = right_actions.child(apply_btn);

            let (badge_text, badge_color) = if self.rust_editing {
                ("Ctrl+Enter to apply", t.accent_ink)
            } else if authored_active {
                ("Live Rust AST", t.axis_y)
            } else if project_backed {
                ("Project Rust", t.accent_ink)
            } else {
                ("Lifted Rust", t.muted)
            };

            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .gap_1()
                .px_2()
                .py(px(2.))
                .border_b_1()
                .border_color(t.rule)
                .bg(t.status)
                .child(
                    div()
                        .text_size(px(t.text_micro))
                        .text_color(badge_color)
                        .whitespace_nowrap()
                        .child(badge_text),
                )
                .child(right_actions)
        });

        let rust_error_banner = (is_rust && self.rust_edit_error.is_some()).then(|| {
            let err_msg = self.rust_edit_error.clone().unwrap_or_default();
            named(
                "source:rust:error",
                div()
                    .id("source-rust-error")
                    .flex_none()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(t.axis_x)
                    .bg(t.status)
                    .text_size(px(t.text_micro))
                    .line_height(px(t.text_micro + 4.))
                    .text_color(t.axis_x)
                    .child(err_msg),
            )
            .flex_none()
        });

        let status_chip = if is_rust {
            let (label, color) = if project_backed {
                ("project".to_owned(), t.accent_ink)
            } else if authored_active {
                ("complete".to_owned(), t.axis_y)
            } else {
                match unlifted_count.unwrap_or(0) {
                    0 => ("complete".to_owned(), t.axis_y),
                    n => (format!("{n} unlifted"), t.muted),
                }
            };
            Some(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .px(px(4.))
                    .rounded(px(t.radius_chip))
                    .bg(t.chip)
                    .text_size(px(t.text_micro))
                    .text_color(color)
                    .child(label),
            )
        } else {
            self.text_dirty.then(|| {
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .px(px(4.))
                    .rounded(px(t.radius_chip))
                    .bg(t.chip)
                    .text_size(px(t.text_micro))
                    .text_color(t.dim)
                    .child("edited")
            })
        };

        let copy_btn = copy_rust.map(|rust_text| {
            let copied = self.source_rust_copied;
            named(
                "source:copy_rust",
                div()
                    .id("source-copy-rust")
                    .flex_none()
                    .px(px(5.))
                    .py(px(2.))
                    .rounded(px(t.radius_chip))
                    .bg(t.chip)
                    .border_1()
                    .border_color(t.rule)
                    .text_size(px(t.text_micro))
                    .text_color(if copied { t.accent_ink } else { t.ink })
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .hover(|style| style.bg(t.hover))
                    .child(if copied { "Copied" } else { "Copy" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                            rust_text.clone(),
                        ));
                        this.source_rust_copied = true;
                        cx.notify();
                    })),
            )
            .flex_none()
        });

        if !include_header {
            let pane = named_div(
                "text:pane",
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .bg(t.card)
                    .children(rust_toolbar)
                    .children(rust_error_banner)
                    .child(lines)
                    .children(preview_status),
            );
            return Some(BuiltTextPane {
                pane,
                status_chip,
                copy_btn,
            });
        }

        let mode_btn =
            |id: &'static str, label: &'static str, target: &'static str, active: bool| {
                named_command(
                    id,
                    "ui.source_mode",
                    json!({ "mode": target }),
                    div()
                        .id(id)
                        .flex_none()
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(t.radius_chip))
                        .bg(if active { t.accent_soft } else { t.chip })
                        .border_1()
                        .border_color(if active { t.accent } else { t.rule })
                        .text_size(px(t.text_micro))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active { t.accent_ink } else { t.muted })
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.call("ui.source_mode", json!({ "mode": target }), cx);
                            cx.notify();
                        })),
                )
                .flex_none()
            };

        let pane = named_div(
            "text:pane",
            div()
                .w(px(400.))
                .h_full()
                .min_h_0()
                .flex()
                .flex_col()
                .flex_none()
                .overflow_hidden()
                .border_l_1()
                .border_color(t.rule)
                .bg(t.card)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .h(px(t.control_height + 8.))
                        .px_2()
                        .border_b_1()
                        .border_color(t.rule)
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap_1()
                                .child(mode_btn("source:mode:rust", "Rust DSL", "rust", is_rust))
                                .child(mode_btn(
                                    "source:mode:program",
                                    "Program",
                                    "program",
                                    !is_rust,
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap_1()
                                .children(status_chip)
                                .children(copy_btn),
                        ),
                )
                .children(rust_toolbar)
                .children(rust_error_banner)
                .child(lines)
                .children(preview_status),
        );
        Some(BuiltTextPane {
            pane,
            status_chip: None,
            copy_btn: None,
        })
    }

    /// The version comparison: what the last comparison found, or the active Pending Patch Review.
    pub(super) fn diff_pane(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.diff_open {
            return None;
        }
        let mut lines = div()
            .id("diff-lines")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();

        if let Some(patch) = &self.pending_patch {
            let drifted = patch.has_drift(&self.session);
            let drift_reasons = patch.drift_reasons(&self.session);
            if drifted {
                lines = lines.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .px_2()
                        .pt_2()
                        .pb_1()
                        .child(named(
                            "diff:patch_drift",
                            div()
                                .id("diff-patch-drift")
                                .p(px(6.))
                                .rounded(px(t.radius_control))
                                .bg(t.status)
                                .border_1()
                                .border_color(t.axis_x)
                                .text_size(px(t.text_micro))
                                .line_height(px(t.text_micro + 4.))
                                .text_color(t.axis_x)
                                .child(format!("Drift detected: {}", drift_reasons.join("; "))),
                        )),
                );
            }

            let unit = patch.review.unit.as_str();
            let delta_v = if patch.review.volume_delta.abs() < 1e-6 {
                0.0
            } else {
                patch.review.volume_delta
            };
            lines = lines
                .child(diff_row_colored(
                    t,
                    "diff:patch_delta_volume".to_owned(),
                    "ΔV".to_owned(),
                    format!("{delta_v:+.2} {unit}³"),
                    t.muted,
                    t.ink,
                ))
                .child(diff_row_colored(
                    t,
                    "diff:patch_delta_faces".to_owned(),
                    "ΔFaces".to_owned(),
                    format!("{:+}", patch.review.faces_delta),
                    t.muted,
                    t.ink,
                ))
                .child(diff_row_colored(
                    t,
                    "diff:patch_delta_edges".to_owned(),
                    "ΔEdges".to_owned(),
                    format!("{:+}", patch.review.edges_delta),
                    t.muted,
                    t.ink,
                ));

            if patch.review.changes.is_empty() && !drifted {
                lines = lines.child(
                    div()
                        .flex_none()
                        .px_2()
                        .py_1()
                        .text_size(px(t.text_body))
                        .text_color(t.muted)
                        .child("No record changes"),
                );
            }

            let mut shown_added = Vec::new();
            let mut shown_removed = Vec::new();
            for id in &patch.added_ids {
                shown_added.push(id.clone());
                lines = lines.child(diff_row_colored(
                    t,
                    format!("diff:added:{id}"),
                    format!("+ {id}"),
                    "added".to_owned(),
                    t.ok,
                    t.ok,
                ));
            }
            for id in &patch.removed_ids {
                shown_removed.push(id.clone());
                lines = lines.child(diff_row_colored(
                    t,
                    format!("diff:removed:{id}"),
                    format!("- {id}"),
                    "removed".to_owned(),
                    t.axis_x,
                    t.axis_x,
                ));
            }

            for change in &patch.review.changes {
                let entity_id = patch
                    .record_to_entity
                    .get(&change.entity)
                    .map(String::as_str)
                    .unwrap_or(&change.entity);
                match change.kind.as_str() {
                    "added" => {
                        if !shown_added.iter().any(|id| id == entity_id)
                            && !patch.modified_ids.iter().any(|id| id == entity_id)
                            && !shown_removed.iter().any(|id| id == entity_id)
                        {
                            shown_added.push(entity_id.to_owned());
                            lines = lines.child(diff_row_colored(
                                t,
                                format!("diff:added:{entity_id}"),
                                format!("+ {entity_id}"),
                                "added".to_owned(),
                                t.ok,
                                t.ok,
                            ));
                        }
                    }
                    "removed" => {
                        if !shown_removed.iter().any(|id| id == entity_id) {
                            shown_removed.push(entity_id.to_owned());
                            lines = lines.child(diff_row_colored(
                                t,
                                format!("diff:removed:{entity_id}"),
                                format!("- {entity_id}"),
                                "removed".to_owned(),
                                t.axis_x,
                                t.axis_x,
                            ));
                        }
                    }
                    _ => {
                        let parameter = change.parameter.as_deref().unwrap_or("value");
                        let before = change
                            .before
                            .as_ref()
                            .map(|v| trimmed_json(&v.0))
                            .unwrap_or_else(|| "none".to_owned());
                        let after = change
                            .after
                            .as_ref()
                            .map(|v| trimmed_json(&v.0))
                            .unwrap_or_else(|| "none".to_owned());
                        lines = lines.child(diff_row_colored(
                            t,
                            format!("diff:row:{entity_id}:{parameter}"),
                            format!("{entity_id} {parameter}"),
                            format!("{before} → {after}"),
                            t.warning,
                            t.ink,
                        ));
                    }
                }
            }

            let accept_btn = {
                let base = div()
                    .id("diff-patch-accept")
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_1()
                    .h(px(t.control_height + 2.))
                    .px_2()
                    .rounded(px(t.radius_control))
                    .text_size(px(t.text_body))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Accept");
                if drifted {
                    named_disabled(
                        "diff:patch_accept",
                        "ui.patch_accept",
                        json!({}),
                        base.bg(t.chip).text_color(t.muted),
                    )
                } else {
                    named_command(
                        "diff:patch_accept",
                        "ui.patch_accept",
                        json!({}),
                        base.bg(t.ok)
                            .text_color(t.on_accent)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.pressed))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.call("ui.patch_accept", json!({}), cx);
                                cx.notify();
                            })),
                    )
                }
            };
            let reject_btn = named_command(
                "diff:patch_reject",
                "ui.patch_reject",
                json!({}),
                div()
                    .id("diff-patch-reject")
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_1()
                    .h(px(t.control_height + 2.))
                    .px_2()
                    .rounded(px(t.radius_control))
                    .bg(t.card)
                    .border_1()
                    .border_color(t.card_border)
                    .text_size(px(t.text_body))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let _ = this.call("ui.patch_reject", json!({}), cx);
                        cx.notify();
                    }))
                    .child("Reject"),
            );

            let footer = div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(t.gap))
                .p(px(t.card_padding))
                .border_t_1()
                .border_color(t.rule)
                .child(accept_btn)
                .child(reject_btn);

            return Some(self.diff_frame(t, "PATCH REVIEW", lines, Some(footer)));
        }

        let Some(diff) = self.diff.as_ref() else {
            lines = lines.child(
                div()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .text_size(px(t.text_body))
                    .text_color(t.muted)
                    .child("No comparison yet"),
            );
            return Some(self.diff_frame(t, "COMPARE WITH SAVED", lines, None));
        };

        let list = |key: &str| -> Vec<String> {
            diff.get(key)
                .and_then(serde_json::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        for id in list("added") {
            lines = lines.child(diff_row(
                t,
                format!("diff:added:{id}"),
                format!("+ {id}"),
                String::new(),
            ));
        }
        for id in list("removed") {
            lines = lines.child(diff_row(
                t,
                format!("diff:removed:{id}"),
                format!("- {id}"),
                String::new(),
            ));
        }
        if let Some(changes) = diff.get("changed").and_then(serde_json::Value::as_array) {
            for change in changes {
                let id = change
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                let parameter = change
                    .get("parameter")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                let before = change.get("before").cloned().unwrap_or_default();
                let after = change.get("after").cloned().unwrap_or_default();
                lines = lines.child(diff_row(
                    t,
                    format!("diff:row:{id}:{parameter}"),
                    format!("{id} {parameter}"),
                    format!("{} → {}", trimmed_json(&before), trimmed_json(&after)),
                ));
            }
        }
        if let Some(volumes) = diff.get("volumes").and_then(serde_json::Value::as_array) {
            for volume in volumes {
                let id = volume
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                let text = match volume.get("refusal").and_then(serde_json::Value::as_str) {
                    Some(reason) => format!("not differenced: {reason}"),
                    None => {
                        let added = volume
                            .get("added")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or_default();
                        let removed = volume
                            .get("removed")
                            .and_then(serde_json::Value::as_f64)
                            .unwrap_or_default();
                        let unit = volume
                            .get("unit")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("");
                        format!("+{} / -{} {unit}³", trimmed(added), trimmed(removed))
                    }
                };
                lines = lines.child(diff_row(
                    t,
                    format!("diff:volume:{id}"),
                    format!("{id} material"),
                    text,
                ));
            }
        }
        Some(self.diff_frame(t, "COMPARE WITH SAVED", lines, None))
    }

    fn diff_frame(
        &self,
        t: &Tokens,
        title: &'static str,
        lines: impl IntoElement,
        footer: Option<Div>,
    ) -> Stateful<Div> {
        named_div(
            "diff",
            div()
                .w(px(240.))
                .h_full()
                .min_h_0()
                .flex()
                .flex_col()
                .flex_none()
                .overflow_hidden()
                .border_l_1()
                .border_color(t.rule)
                .bg(t.card)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .h(px(t.control_height + 8.))
                        .px_2()
                        .border_b_1()
                        .border_color(t.rule)
                        .text_size(px(t.text_caption))
                        .text_color(t.muted)
                        .child(title),
                )
                .child(lines)
                .children(footer.map(|f| f.flex_none())),
        )
    }

    /// The agent journal: what the channel carried, newest first, with category filters, Locate,
    /// and guarded Undo.
    pub(super) fn agent_pane(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.agent_open {
            return None;
        }
        let state = self.agent_state();
        let mut lines = div()
            .id("agent-lines")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();

        let filtered: Vec<(usize, &crate::agent::Entry)> = state
            .journal
            .iter()
            .enumerate()
            .filter(|(_, entry)| match self.agent_filter {
                AgentFilterName::All => true,
                AgentFilterName::Mutations => entry.mutated,
                AgentFilterName::Refused => !entry.ok,
            })
            .collect();

        if filtered.is_empty() {
            lines = lines.child(
                div()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .text_size(px(t.text_body))
                    .text_color(t.muted)
                    .child(if state.journal.is_empty() {
                        "No agent calls yet"
                    } else {
                        "No matching entries"
                    }),
            );
        }

        let current_revision = self.session.revision();
        let undo_depth = self.session.undo_depth();

        for (index, entry) in filtered {
            let verdict = if entry.ok {
                format!("ok · {:.1} ms", entry.elapsed_ms)
            } else {
                format!(
                    "{} · {:.1} ms",
                    entry.kind.as_deref().unwrap_or("refused"),
                    entry.elapsed_ms
                )
            };
            let target_opt = entry.locate_target().map(str::to_owned);
            let title = match &target_opt {
                Some(target) => format!("{} · {target}", entry.command),
                None => entry.command.clone(),
            };
            let locate_btn = target_opt.map(|target| {
                let target_exists = self.session.features().iter().any(|f| f.id == target);
                let click_target = target.clone();
                let base = div()
                    .id(("agent-locate", index))
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(t.row_height))
                    .px(px(6.))
                    .rounded(px(t.radius_chip))
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Locate");
                if target_exists {
                    named_command(
                        format!("agent:locate:{index}"),
                        "ui.agent_locate",
                        json!({ "target": target }),
                        base.bg(t.chip)
                            .text_color(t.ink)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let _ = this.call(
                                    "ui.agent_locate",
                                    json!({ "target": click_target.clone() }),
                                    cx,
                                );
                                cx.notify();
                            })),
                    )
                } else {
                    named_disabled(
                        format!("agent:locate:{index}"),
                        "ui.agent_locate",
                        json!({ "target": target }),
                        base.bg(t.status).text_color(t.muted),
                    )
                }
            });

            let can_undo = entry.ok
                && entry.mutated
                && entry.revision_after == current_revision
                && undo_depth > 0;
            let seq = entry.sequence;
            let undo_btn = {
                let base = div()
                    .id(("agent-undo", index))
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(t.row_height))
                    .px(px(6.))
                    .rounded(px(t.radius_chip))
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Undo");
                if can_undo {
                    named_command(
                        format!("agent:undo:{index}"),
                        "ui.agent_undo",
                        json!({ "sequence": seq }),
                        base.bg(t.accent_soft)
                            .text_color(t.accent_ink)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let _ = this.call("ui.agent_undo", json!({ "sequence": seq }), cx);
                                cx.notify();
                            })),
                    )
                } else {
                    named_disabled(
                        format!("agent:undo:{index}"),
                        "ui.agent_undo",
                        json!({ "sequence": seq }),
                        base.bg(t.status).text_color(t.muted),
                    )
                }
            };

            let refusal_snippet = (!entry.ok).then(|| entry.message.clone()).flatten();

            lines = lines.child(
                named(
                    format!("agent:row:{index}"),
                    div()
                        .id(("agent-row", index))
                        .flex()
                        .flex_col()
                        .flex_none()
                        .gap(px(2.))
                        .px_2()
                        .py_1()
                        .border_b_1()
                        .border_color(t.rule)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .min_w_0()
                                        .flex_1()
                                        .child(
                                            div()
                                                .size(px(5.))
                                                .rounded_full()
                                                .flex_none()
                                                .bg(if entry.ok { t.ok } else { t.axis_x }),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .text_ellipsis()
                                                .whitespace_nowrap()
                                                .text_size(px(t.text_body))
                                                .text_color(t.ink)
                                                .child(title),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(t.text_micro))
                                        .text_color(t.muted)
                                        .whitespace_nowrap()
                                        .child(format!("#{}", entry.sequence)),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(t.text_caption))
                                .text_color(if entry.ok { t.muted } else { t.axis_x })
                                .whitespace_nowrap()
                                .child(format!(
                                    "{verdict} · rev {} → {}",
                                    entry.revision_before, entry.revision_after
                                )),
                        )
                        .children(refusal_snippet.map(|msg| {
                            div()
                                .min_w_0()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(t.text_micro))
                                .text_color(t.dim)
                                .child(msg)
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .pt(px(1.))
                                .children(locate_btn)
                                .child(undo_btn),
                        ),
                )
                .flex_none(),
            );
        }

        let filter_pill = |handle_name: &'static str,
                           id: &'static str,
                           variant: AgentFilterName,
                           filter_word: &'static str,
                           label: &'static str| {
            let active = self.agent_filter == variant;
            named_command(
                handle_name,
                "ui.agent_filter",
                json!({ "filter": filter_word }),
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(t.row_height))
                    .px(px(6.))
                    .rounded(px(t.radius_chip))
                    .bg(if active { t.accent_soft } else { t.chip })
                    .text_size(px(t.text_micro))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if active { t.accent_ink } else { t.dim })
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.call("ui.agent_filter", json!({ "filter": filter_word }), cx);
                        cx.notify();
                    }))
                    .child(label),
            )
        };

        Some(named_div(
            "agent",
            div()
                .w(px(260.))
                .h_full()
                .min_h_0()
                .flex()
                .flex_col()
                .flex_none()
                .overflow_hidden()
                .border_l_1()
                .border_color(t.rule)
                .bg(t.card)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .h(px(t.row_height + 6.))
                        .px_2()
                        .border_b_1()
                        .border_color(t.rule)
                        .text_size(px(t.text_micro))
                        .text_color(t.muted)
                        .child("AGENT")
                        .child(if state.listening {
                            format!("listening · {} calls", state.calls)
                        } else {
                            "closed".to_owned()
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(4.))
                        .px_2()
                        .py_1()
                        .border_b_1()
                        .border_color(t.rule)
                        .child(filter_pill(
                            "agent:filter:all",
                            "agent-filter-all",
                            AgentFilterName::All,
                            "all",
                            "All",
                        ))
                        .child(filter_pill(
                            "agent:filter:mutations",
                            "agent-filter-mutations",
                            AgentFilterName::Mutations,
                            "mutations",
                            "Mutations",
                        ))
                        .child(filter_pill(
                            "agent:filter:refused",
                            "agent-filter-refused",
                            AgentFilterName::Refused,
                            "refused",
                            "Refused",
                        )),
                )
                .child(lines),
        ))
    }

    /// The bill of materials: one row per definition, computed from the occurrences.
    ///
    /// Read from the session rather than kept here, so changing a part's width shows a new
    /// total without anyone editing the list the window is drawing.
    pub(super) fn bom_pane(&self, t: &Tokens, _cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.bom_open {
            return None;
        }
        let rows = self.session.bom();
        let mut lines = div()
            .id("bom-lines")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if rows.is_empty() {
            lines = lines.child(
                div()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .text_size(px(t.text_body))
                    .text_color(t.muted)
                    .child("No occurrences yet"),
            );
        }
        for row in rows {
            lines = lines.child(
                named(
                    format!("bom:row:{}", row.definition),
                    div()
                        .id(format!("bom-row:{}", row.definition))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .h(px(t.row_height))
                        .text_size(px(t.text_body))
                        .child(
                            div()
                                .min_w_0()
                                .text_ellipsis()
                                .text_color(t.ink)
                                .child(format!("{} ×{}", row.name, row.quantity)),
                        )
                        .child(
                            div()
                                .text_size(px(t.text_caption))
                                .text_color(t.muted)
                                .whitespace_nowrap()
                                .child(format!("{} {}³", trimmed(row.volume), row.unit)),
                        ),
                )
                .flex_none(),
            );
        }
        Some(named_div(
            "bom",
            div()
                .w(px(220.))
                .h_full()
                .min_h_0()
                .flex()
                .flex_col()
                .flex_none()
                .overflow_hidden()
                .border_l_1()
                .border_color(t.rule)
                .bg(t.card)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .h(px(t.control_height + 8.))
                        .px_2()
                        .border_b_1()
                        .border_color(t.rule)
                        .text_size(px(t.text_caption))
                        .text_color(t.muted)
                        .child("BILL OF MATERIALS"),
                )
                .child(lines),
        ))
    }

    /// The design project the window opened: its parts, and the answer its own check printed.
    ///
    /// The check is the project's, not the window's: this pane displays what the builder
    /// answered, including the source line each finding's feature came from.
    pub(super) fn design_pane(&self, t: &Tokens, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let project = self.session.design()?;
        let active_file = active_design_file(project, self.session.design_reveal());
        let design_source_text = (!active_file.is_empty())
            .then(|| std::fs::read_to_string(project.dir.join(&active_file)).ok())
            .flatten();
        let has_design_source = design_source_text
            .as_deref()
            .is_some_and(|text| !text.is_empty());
        let mut rows = div().id("design-rows").flex().flex_col();
        rows = if has_design_source {
            rows.flex_shrink_0().max_h(px(240.)).overflow_y_scroll()
        } else {
            rows.flex_1().min_h_0().overflow_y_scroll()
        };
        // A picked face is a control: pressing it says which statement the face is written in and
        // which of that statement's numbers it is, and the line it reveals can then be stepped.
        if let Some(pick) = self
            .session
            .view()
            .selection()
            .preselect()
            .or_else(|| self.session.view().selection().picks().first())
            .cloned()
        {
            let params = json!({ "entity": pick.entity.to_string(), "index": pick.index });
            let pressed = params.clone();
            rows = rows.child(
                named_command(
                    "design:pick",
                    "design.pick",
                    params,
                    div()
                        .id("design-pick")
                        .flex_none()
                        .px_2()
                        .py_1()
                        .text_size(px(t.text_caption))
                        .text_color(t.muted)
                        .child("the picked face's number"),
                )
                .flex_none()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let _ = this.call("design.pick", pressed.clone(), cx);
                })),
            );
        }
        if let Some((file, line, snippet)) = self.session.design_reveal() {
            rows = rows.child(
                named(
                    format!("design:source:{file}:{line}"),
                    div()
                        .id("design-source")
                        .flex()
                        .flex_col()
                        .flex_none()
                        .gap_1()
                        .px_2()
                        .py_1()
                        .text_size(px(t.text_caption))
                        .child(div().text_color(t.muted).child(format!("{file}:{line}")))
                        .child(div().text_color(t.ink).child(snippet.clone())),
                )
                .flex_none(),
            );
            // The numbers on that line become controls: a person steps a value and the tool
            // writes one statement, reloads the project and shows the answer that comes back.
            if let Some((part, feature)) = project.record_at(file, *line) {
                let path = project.dir.join(file).display().to_string();
                let inside = project.dir.join(file);
                let _ = inside;
                // The statement, not the line it starts on: a formatter spreads a long call, and
                // a number on the second line is still a number a person can step here.
                let statement = project
                    .statement_at(file, *line)
                    .unwrap_or_else(|| snippet.clone());
                let literals = crate::session::design::literals(&statement);
                let mut line_controls = div().flex().items_center().gap_2().px_2();
                for (index, literal) in literals.iter().enumerate() {
                    let value: f64 = literal.parse().unwrap_or_default();
                    for (label, delta) in [("less", -0.25), ("more", 0.25)] {
                        let step = format!("{:.2}", value + delta);
                        let params = json!({
                            "path": path.clone(),
                            "part": part.clone(),
                            "feature": feature.clone(),
                            "from": (*literal).to_string(),
                            // The control steps the number a person sees at this position, not
                            // the first one on the line that happens to read the same.
                            "nth": index,
                            "to": step,
                        });
                        let pressed = params.clone();
                        line_controls = line_controls.child(
                            named_command(
                                format!("design:literal:{index}:{label}"),
                                "design.edit",
                                params,
                                div()
                                    .id(format!("design-literal:{index}:{label}"))
                                    .px_1()
                                    .text_size(px(t.text_caption))
                                    .text_color(t.muted)
                                    .child(if label == "more" { "+" } else { "-" }),
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let _ = this.call("design.edit", pressed.clone(), cx);
                                },
                            )),
                        );
                    }
                    // The number itself is the handle a person drags: pressing it and moving
                    // sideways steps it, which is the same edit the buttons make.
                    let dragged = LiteralDrag {
                        path: path.clone(),
                        part: part.clone(),
                        feature: feature.clone(),
                        nth: index,
                        literal: (*literal).to_string(),
                        start_x: 0.0,
                        start_value: value,
                        steps: 0,
                    };
                    line_controls = line_controls.child(named(
                        format!("design-literal:{index}:value"),
                        div()
                            .px_1()
                            .text_size(px(t.text_caption))
                            .text_color(t.muted)
                            .child((*literal).to_string())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event, window, cx| {
                                    this.begin_literal_drag(dragged.clone(), event, window, cx);
                                }),
                            ),
                    ));
                }
                rows = rows.child(named("design:literals", line_controls).flex_none());
                // The statements the window knows how to write, one press each: a person adds a step
                // without writing a Rust expression. The defaults are the closure's own (a 1.5 mm
                // wall open at the top, a 1 mm equal-radius fillet); the part's rules say whether
                // they are enough.
                let mut adders = div().flex().items_center().gap_2().px_2();
                // The quantity the press will write, stepped before the press: a wall for `hollow`,
                // a radius for `round`, and nothing for `join`.
                for (name, delta, label) in [
                    ("design:add:amount:less", -0.25, "-"),
                    ("design:add:amount:more", 0.25, "+"),
                ] {
                    adders = adders.child(named(
                        name,
                        div()
                            .id(name)
                            .px_1()
                            .text_size(px(t.text_caption))
                            .text_color(t.muted)
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.adder_amount = (this.adder_amount + delta).clamp(0.25, 100.0);
                                cx.notify();
                            })),
                    ));
                }
                adders = adders.child(named(
                    "design:add:amount",
                    div()
                        .text_size(px(t.text_caption))
                        .text_color(t.muted)
                        .child(format!("{:.2} mm", self.adder_amount)),
                ));
                for (statement, label) in [
                    ("shell", "+ hollow"),
                    ("fillet", "+ round"),
                    ("join", "+ join"),
                ] {
                    let params = json!({
                        "path": path.clone(),
                        "part": part.clone(),
                        "after": feature.clone(),
                        "statement": statement,
                        "amount": self.adder_amount,
                    });
                    let pressed = params.clone();
                    adders = adders.child(
                        named_command(
                            format!("design:add:{statement}"),
                            "design.add",
                            params,
                            div()
                                .px_1()
                                .text_size(px(t.text_caption))
                                .text_color(t.accent)
                                .child(label),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.call("design.add", pressed.clone(), cx);
                        })),
                    );
                }
                rows = rows.child(named("design:adders", adders).flex_none());
            }
        }
        for part in project.parts() {
            rows = rows.child(
                named(
                    format!("design:part:{part}"),
                    div()
                        .id(format!("design-part:{part}"))
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .h(px(t.row_height))
                        .text_size(px(t.text_body))
                        .text_color(t.ink)
                        .child(part),
                )
                .flex_none(),
            );
        }
        for finding in &project.findings {
            let failed = finding.outcome != "ok";
            let source = project
                .source_of(&finding.entity)
                .or_else(|| project.source_for_part(&finding.entity));
            let pressed = finding.entity.clone();
            let hover_entity = finding.entity.clone();
            let summary = format!("{} {} {}", finding.entity, finding.value, finding.outcome);
            rows = rows.child(
                named_command(
                    format!("design:finding:{}:{}", finding.entity, finding.subject),
                    "design.open_source",
                    json!({ "part": pressed.clone() }),
                    div()
                        .id(format!("design-finding:{}", finding.subject))
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .h(px(t.row_height))
                        .text_size(px(t.text_caption))
                        .cursor_pointer()
                        .hover(|style| style.bg(t.hover))
                        .child(
                            div()
                                .min_w_0()
                                .text_ellipsis()
                                .text_color(if failed { t.warning } else { t.muted })
                                .child(summary),
                        )
                        .child(
                            div()
                                .whitespace_nowrap()
                                .text_color(t.muted)
                                .child(source.unwrap_or_default()),
                        ),
                )
                .flex_none()
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    this.diagnostic_hover = if *hovered {
                        this.resolve_diagnostic_entities(&hover_entity)
                    } else {
                        Vec::new()
                    };
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let _ = this.call("design.open_source", json!({ "part": pressed.clone() }), cx);
                })),
            );
        }
        let design_source_section = design_source_text
            .filter(|text| !text.is_empty())
            .map(|src| {
                let statements = cadio_design::locate_statements(&src).unwrap_or_default();
                let resolved = self.resolved_selection_source_entities();
                let mut linked_lines: Vec<usize> = Vec::new();
                for eid in &resolved {
                    let base_eid = eid.split('#').next().unwrap_or(eid.as_str());
                    for stmt in &statements {
                        if entity_matches_statement(eid, &stmt.part, &stmt.feature) {
                            if let Some(loop_ln) = stmt.loop_line
                                && !linked_lines.contains(&loop_ln)
                            {
                                linked_lines.push(loop_ln);
                            }
                            for ln in stmt.start_line..=stmt.end_line {
                                if !linked_lines.contains(&ln) {
                                    linked_lines.push(ln);
                                }
                            }
                        }
                    }
                    for record in &project.document.program {
                        if (record.id == *eid || record.id == base_eid)
                            && let Some(at) = &record.at
                            && at.file == active_file
                        {
                            let ln = at.line as usize;
                            if !linked_lines.contains(&ln) {
                                linked_lines.push(ln);
                            }
                        }
                    }
                }
                if let Some(scroll_idx) = self.pending_design_scroll.get() {
                    if f32::from(self.design_scroll.bounds().size.height) > 0.0 {
                        self.design_scroll.scroll_to_item(scroll_idx);
                        self.pending_design_scroll.set(None);
                    } else {
                        self.design_scroll.set_offset(gpui_kit::point(
                            px(0.),
                            px(-((scroll_idx.saturating_sub(2)) as f32 * t.row_height)),
                        ));
                    }
                }
                let mut list = div()
                    .id("design-source-lines")
                    .track_scroll(&self.design_scroll)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(t.rule)
                    .overflow_y_scroll();
                for (idx, line_text) in src.lines().enumerate() {
                    let line_num = idx + 1;
                    let is_linked = linked_lines.contains(&line_num);
                    let is_hovered = self.design_hover_line == Some(line_num)
                        || (!self.text_open && self.source_hover_line == Some(line_num));
                    let click_file = active_file.clone();
                    let mut row = div()
                        .id(("design-line", line_num))
                        .flex()
                        .flex_row()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .h(px(t.row_height))
                        .bg(if is_linked {
                            t.accent_soft
                        } else if is_hovered {
                            t.hover
                        } else {
                            t.card
                        })
                        .hover(|style| style.bg(t.hover))
                        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                            if *hovered {
                                this.design_hover_line = Some(line_num);
                                let entities = this.design_line_entities(line_num);
                                this.source_hover_entities = entities.clone();
                                let primary_pick = entities.first().map(|id| cadio_viewer::Pick {
                                    entity: cadio_viewer::EntityId::new(id),
                                    kind: cadio_viewer::PickKind::Face,
                                    index: 0,
                                    depth: 0.0,
                                });
                                this.session.view_mut().selection_mut().hover(primary_pick);
                            } else if this.design_hover_line == Some(line_num) {
                                this.design_hover_line = None;
                                this.source_hover_entities.clear();
                                this.session.view_mut().selection_mut().hover(None);
                            }
                            cx.notify();
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !click_file.is_empty() {
                                let _ = this
                                    .session
                                    .reveal_source(&format!("{click_file}:{line_num}"));
                                cx.notify();
                            }
                        }))
                        .child(
                            div()
                                .w(px(24.))
                                .flex_shrink_0()
                                .text_size(px(t.text_caption))
                                .text_color(if is_linked { t.accent_ink } else { t.muted })
                                .child(format!("{line_num}")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(px(t.text_caption))
                                .text_color(if is_linked { t.accent_ink } else { t.ink })
                                .child(line_text.to_owned()),
                        );
                    if is_linked {
                        row = row.border_l_2().border_color(t.accent);
                    }
                    let wrapped = named(format!("design:line:{line_num}"), row).flex_none();
                    let final_row = if !self.text_open {
                        named(format!("source:line:{line_num}"), wrapped).flex_none()
                    } else {
                        wrapped
                    };
                    list = list.child(final_row);
                }
                list
            });

        Some(named_div(
            "design",
            div()
                .w(px(260.))
                .h_full()
                .min_h_0()
                .flex()
                .flex_col()
                .flex_none()
                .overflow_hidden()
                .border_l_1()
                .border_color(t.rule)
                .bg(t.card)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .h(px(t.control_height + 8.))
                        .px_2()
                        .text_size(px(t.text_caption))
                        .text_color(t.muted)
                        .child(project.header.clone()),
                )
                .child(
                    named(
                        format!("design:status:{}", project.status_word()),
                        div()
                            .flex_none()
                            .px_2()
                            .py_1()
                            .text_size(px(t.text_caption))
                            .text_color(
                                if project.status == crate::session::design::RunStatus::Passed {
                                    t.muted
                                } else {
                                    t.ink
                                },
                            )
                            .child(project.status_word()),
                    )
                    .flex_none(),
                )
                .child(rows)
                .children(design_source_section),
        ))
    }
}

fn entity_matches_statement(eid: &str, part: &str, feature: &str) -> bool {
    let segs: Vec<&str> = eid.split('/').collect();
    segs.windows(2).any(|pair| {
        let p = pair[0].split('#').next().unwrap_or(pair[0]);
        let f = pair[1].split('#').next().unwrap_or(pair[1]);
        p == part && f == feature
    })
}

fn active_design_file(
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

/// One line of the comparison pane: a label on the left, the values on the right.
fn diff_row(t: &Tokens, name: String, label: String, value: String) -> Stateful<Div> {
    diff_row_colored(t, name, label, value, t.ink, t.muted)
}

fn diff_row_colored(
    t: &Tokens,
    name: String,
    label: String,
    value: String,
    label_color: Rgba,
    value_color: Rgba,
) -> Stateful<Div> {
    let label_name = format!("{name}:label");
    let value_name = format!("{name}:value");
    named(
        name.clone(),
        div()
            .id(name)
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2()
            .h(px(t.row_height))
            .text_size(px(t.text_body))
            .child(named_div(
                label_name,
                div()
                    .flex_none()
                    .max_w(px(112.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_color(label_color)
                    .child(label),
            ))
            .child(named_div(
                value_name,
                div()
                    .min_w_0()
                    .flex_1()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_right()
                    .text_size(px(t.text_caption))
                    .text_color(value_color)
                    .child(value),
            )),
    )
    .flex_none()
}

/// A value from the comparison as a short string: numbers trimmed, everything else compact.
fn trimmed_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Number(number) => number
            .as_f64()
            .map(trimmed)
            .unwrap_or_else(|| number.to_string()),
        serde_json::Value::Null => "none".to_owned(),
        serde_json::Value::Array(items) => {
            if items.is_empty() {
                "[]".to_owned()
            } else if items
                .iter()
                .all(|item| item.as_object().is_some_and(|map| map.contains_key("kind")))
            {
                format!("{} constraints", items.len())
            } else {
                let compact = value.to_string();
                if compact.len() > 24 {
                    format!("{} items", items.len())
                } else {
                    compact
                }
            }
        }
        other => other.to_string(),
    }
}

/// A number as short as it can be without losing what a drawing uses: three decimals.
fn trimmed(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::trimmed_json;
    use serde_json::json;

    #[test]
    fn trimmed_json_summarizes_constraint_and_long_arrays() {
        assert_eq!(trimmed_json(&json!([])), "[]");
        assert_eq!(
            trimmed_json(&json!([
                { "kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0 },
                { "kind": "horizontal", "segment": 0 },
                { "kind": "vertical", "segment": 1 },
            ])),
            "3 constraints"
        );
        assert_eq!(
            trimmed_json(&json!([
                [0.0, 0.0],
                [35.0, 1.0],
                [36.0, 18.0],
                [-1.0, 17.0]
            ])),
            "4 items"
        );
        assert_eq!(trimmed_json(&json!([1, 2, 3])), "[1,2,3]");
        assert_eq!(trimmed_json(&json!(null)), "none");
        assert_eq!(trimmed_json(&json!(12.500)), "12.5");
    }
}
