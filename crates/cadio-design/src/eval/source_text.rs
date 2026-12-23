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
        } => rewrite_span(
            source,
            *byte_start,
            *byte_end,
            *value,
            None,
            new_value,
            false,
        ),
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
            false,
        ),
    }
}

/// Safely rewrite the numeric literal of a declared `#[param]` constant in `source`, preserving
/// all comments, formatting, loops, and formulas.
///
/// Refuses formula-locked and loop-locked declarations (`EditError::FormulaLocked` /
/// `EditError::LoopLocked`) and validates finite values against any declared `#[param(range = ...)]`
/// bounds.
pub fn rewrite_param_literal(
    source: &str,
    name: &str,
    new_value: f64,
) -> Result<String, EditError> {
    if !new_value.is_finite() {
        return Err(EditError::InvalidValue(format!(
            "expected a finite value for `{name}`, got {new_value}"
        )));
    }
    let evaluated =
        super::eval_rust_dsl(source).map_err(|err| EditError::Unparsable(err.to_string()))?;
    let param = evaluated
        .declared_params
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| EditError::Missing {
            what: "parameter",
            name: name.to_owned(),
        })?;
    if let Some((lo, hi)) = param.range
        && (new_value < lo || new_value > hi)
    {
        return Err(EditError::InvalidValue(format!(
            "parameter `{name}` value {new_value} is outside declared range {lo}..={hi}"
        )));
    }
    match &param.ownership {
        AstOwnership::FormulaLocked { .. } | AstOwnership::LoopLocked { .. } => {
            rewrite_ast_binding(source, &param.ownership, new_value)
        }
        AstOwnership::DirectLiteral {
            byte_start,
            byte_end,
            value,
            ..
        } => rewrite_span(
            source,
            *byte_start,
            *byte_end,
            *value,
            Some(name),
            new_value,
            param.is_integer,
        ),
        AstOwnership::SingleVar {
            byte_start,
            byte_end,
            value,
            ..
        } => rewrite_span(
            source,
            *byte_start,
            *byte_end,
            *value,
            Some(name),
            new_value,
            param.is_integer,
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
    as_integer: bool,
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

    let replacement = if as_integer {
        let trimmed = slice.strip_prefix('-').unwrap_or(slice);
        let suffix = syn::parse_str::<syn::LitInt>(trimmed)
            .ok()
            .map(|lit| lit.suffix().to_owned())
            .unwrap_or_default();
        format!("{}{suffix}", new_value.round() as i64)
    } else {
        fmt_rust_float(new_value)
    };
    let mut edited = source.to_owned();
    edited.replace_range(byte_start..byte_end, &replacement);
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
    if syn::parse_str::<syn::LitInt>(trimmed).is_ok()
        || syn::parse_str::<syn::LitFloat>(trimmed).is_ok()
    {
        return true;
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

#[cfg(test)]
mod tests {
    use super::rewrite_param_literal;
    use crate::eval::{AstOwnership, eval_rust_dsl};
    use crate::source::EditError;

    #[test]
    fn declared_params_metadata_and_literal_writeback_preserve_comments_and_reject_locked() {
        let source = r#"// Keep this header comment intact.
use cadio_design::prelude::*;

#[param(range = 0.0..360.0)]
const crank_deg: f64 = 45.0; // inline comment

#[param(range = 10.0..=50.0)]
const bore: Length = 21.0.mm();

#[param(range = 1..=8)]
const rib_count: usize = 4usize;

const BASE_COUNT: usize = 4;

#[param(range = 1..=8)]
const alias_count: usize = BASE_COUNT;

#[param(range = 5.0..=25.0)]
const radius: Length = bore / 2.0;

pub fn flange() -> Part {
    let mut part = Part::new("flange")
        .cylinder("body", radius, 10.0.mm());
    for i in 0..rib_count {
        part = part.box_(&format!("rib_{i}"), 2.0.mm(), 4.0.mm(), 1.0.mm(), 1.0.mm());
    }
    part
}
"#;
        let eval = eval_rust_dsl(source).expect("valid parametric design");
        assert_eq!(eval.declared_params.len(), 5);

        assert_eq!(eval.declared_params[0].name, "crank_deg");
        assert_eq!(eval.declared_params[0].value, 45.0);
        assert_eq!(eval.declared_params[0].range, Some((0.0, 360.0)));
        assert_eq!(eval.declared_params[0].unit, "°");
        assert!(eval.declared_params[0].ownership.is_writable());

        assert_eq!(eval.declared_params[1].name, "bore");
        assert_eq!(eval.declared_params[1].value, 21.0);
        assert_eq!(eval.declared_params[1].range, Some((10.0, 50.0)));
        assert_eq!(eval.declared_params[1].unit, "mm");
        assert!(eval.declared_params[1].ownership.is_writable());

        assert_eq!(eval.declared_params[2].name, "rib_count");
        assert!(eval.declared_params[2].is_integer);
        assert!(eval.declared_params[2].ownership.is_writable());

        assert_eq!(eval.declared_params[3].name, "alias_count");
        assert!(eval.declared_params[3].is_integer);
        assert!(!eval.declared_params[3].ownership.is_writable());
        assert!(matches!(
            eval.declared_params[3].ownership,
            AstOwnership::FormulaLocked { .. }
        ));

        assert_eq!(eval.declared_params[4].name, "radius");
        assert!(!eval.declared_params[4].ownership.is_writable());
        assert!(matches!(
            eval.declared_params[4].ownership,
            AstOwnership::FormulaLocked { .. }
        ));

        let updated = rewrite_param_literal(source, "crank_deg", 142.5).expect("rewrite crank_deg");
        assert!(updated.contains("// Keep this header comment intact."));
        assert!(updated.contains("const crank_deg: f64 = 142.5; // inline comment"));

        let updated_bore = rewrite_param_literal(&updated, "bore", 24.0).expect("rewrite bore");
        assert!(updated_bore.contains("const bore: Length = 24.0.mm();"));

        let updated_int =
            rewrite_param_literal(&updated_bore, "rib_count", 6.0).expect("rewrite int");
        assert!(updated_int.contains("const rib_count: usize = 6usize;"));
        let reeval = eval_rust_dsl(&updated_int).expect("rewritten source re-evaluates");
        assert_eq!(reeval.declared_params[0].value, 142.5);
        assert_eq!(reeval.declared_params[1].value, 24.0);
        assert_eq!(reeval.declared_params[2].value, 6.0);
        assert_eq!(reeval.declared_params[3].value, 4.0);
        assert_eq!(reeval.declared_params[4].value, 12.0);

        let alias_err = rewrite_param_literal(source, "alias_count", 6.0)
            .expect_err("integer alias param must be formula-locked");
        assert!(
            matches!(alias_err, EditError::FormulaLocked { .. }),
            "got {alias_err:?}"
        );

        let err = rewrite_param_literal(source, "radius", 15.0)
            .expect_err("formula-locked param must be refused");
        assert!(
            matches!(err, EditError::FormulaLocked { .. }),
            "got {err:?}"
        );

        let oob = rewrite_param_literal(source, "bore", 99.0)
            .expect_err("out-of-range value must be refused");
        assert!(matches!(oob, EditError::InvalidValue(_)), "got {oob:?}");
    }
}
