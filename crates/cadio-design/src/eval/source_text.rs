//! Source-span indexing and literal rewrites for the Rust DSL.

use proc_macro2::Span;

use super::{AstOwnership, DslEvalError};
use crate::source::EditError;

/// Rewrite a writable AST binding (`DirectLiteral` or `SingleVar`) in place, preserving all
/// comments, formatting, loops, and formulas. Refuses `FormulaLocked` and `LoopLocked`.
pub fn rewrite_ast_binding(
    source: &str,
    target: &AstOwnership,
    new_value: f64,
) -> Result<String, EditError> {
    match target {
        AstOwnership::FormulaLocked { expr, line, .. } => Err(EditError::FormulaLocked {
            expr: expr.clone(),
            line: *line,
        }),
        AstOwnership::LoopLocked {
            loop_line, expr, ..
        } => Err(EditError::LoopLocked {
            expr: expr.clone(),
            loop_line: *loop_line,
        }),
        AstOwnership::DirectLiteral {
            byte_start,
            byte_end,
            value,
            ..
        } => rewrite_span(source, *byte_start, *byte_end, *value, None, new_value),
        AstOwnership::SingleVar {
            name,
            byte_start,
            byte_end,
            value,
            ..
        } => rewrite_span(
            source,
            *byte_start,
            *byte_end,
            *value,
            Some(name.as_str()),
            new_value,
        ),
    }
}

fn rewrite_span(
    source: &str,
    byte_start: usize,
    byte_end: usize,
    expected_value: f64,
    var_name: Option<&str>,
    new_value: f64,
) -> Result<String, EditError> {
    if !new_value.is_finite() {
        return Err(EditError::InvalidValue(format!(
            "expected a finite float, got {new_value}"
        )));
    }
    syn::parse_file(source).map_err(|err| EditError::Unparsable(err.to_string()))?;

    let label = var_name.unwrap_or("literal");
    if byte_start >= byte_end
        || byte_end > source.len()
        || !source.is_char_boundary(byte_start)
        || !source.is_char_boundary(byte_end)
    {
        return Err(EditError::NoLiteral {
            name: label.to_owned(),
            value: fmt_rust_float(expected_value),
        });
    }

    let slice = &source[byte_start..byte_end];
    if !is_numeric_literal_slice(slice) {
        return Err(EditError::NoLiteral {
            name: label.to_owned(),
            value: fmt_rust_float(expected_value),
        });
    }

    let mut edited = source.to_owned();
    edited.replace_range(byte_start..byte_end, &fmt_rust_float(new_value));
    syn::parse_file(&edited).map_err(|err| EditError::Unparsable(err.to_string()))?;
    Ok(edited)
}

fn is_numeric_literal_slice(slice: &str) -> bool {
    let trimmed = slice.strip_prefix('-').unwrap_or(slice);
    let Some(first) = trimmed.as_bytes().first() else {
        return false;
    };
    if !first.is_ascii_digit() {
        return false;
    }
    let clean: String = slice.chars().filter(|&c| c != '_').collect();
    let without_suffix = clean
        .strip_suffix("f64")
        .or_else(|| clean.strip_suffix("f32"))
        .unwrap_or(&clean);
    without_suffix.parse::<f64>().is_ok()
}

pub(super) fn fmt_rust_float(value: f64) -> String {
    let clean = if value == 0.0 { 0.0 } else { value };
    let text = format!("{clean}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        text
    } else {
        format!("{text}.0")
    }
}

// --- Source Indexing ---

pub(super) struct SourceIndex<'a> {
    source: &'a str,
    line_starts: Vec<usize>,
}

impl<'a> SourceIndex<'a> {
    pub(super) fn new(source: &'a str) -> Self {
        let mut line_starts = vec![0];
        for (idx, b) in source.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(idx + 1);
            }
        }
        Self {
            source,
            line_starts,
        }
    }

    fn offset(&self, pos: proc_macro2::LineColumn) -> usize {
        let line_idx = pos.line.saturating_sub(1);
        let Some(&line_start) = self.line_starts.get(line_idx) else {
            return self.source.len();
        };
        let line_end = self
            .line_starts
            .get(line_idx + 1)
            .copied()
            .unwrap_or(self.source.len());
        let line_slice = &self.source[line_start..line_end];
        let mut chars = line_slice.char_indices();
        for _ in 0..pos.column {
            if chars.next().is_none() {
                return line_end;
            }
        }
        line_start + chars.next().map(|(off, _)| off).unwrap_or(line_slice.len())
    }

    pub(super) fn span_range(&self, span: Span) -> (usize, usize) {
        (self.offset(span.start()), self.offset(span.end()))
    }

    pub(super) fn slice(&self, span: Span) -> &str {
        let (start, end) = self.span_range(span);
        if start <= end && end <= self.source.len() {
            &self.source[start..end]
        } else {
            ""
        }
    }

    pub(super) fn line_col(&self, span: Span) -> (usize, usize) {
        let pos = span.start();
        (pos.line.max(1), pos.column + 1)
    }

    pub(super) fn err(&self, span: Span, message: impl Into<String>) -> DslEvalError {
        let (line, column) = self.line_col(span);
        DslEvalError::new(line, column, message)
    }
}
