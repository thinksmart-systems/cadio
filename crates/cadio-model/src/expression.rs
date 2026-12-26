//! Pure-Rust deterministic expression parser, parameter evaluator, and binding applicator.
//!
//! Parameters are named scalar expressions (`[A-Za-z_][A-Za-z0-9_]*`) evaluated in
//! topological dependency order with cycle detection. Bindings apply evaluated scalar
//! values to existing JSON fields and array elements on a command `Record`.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Number, Value};

use crate::document::Record;

/// Why an expression, parameter graph, or binding target could not be evaluated or applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExpressionError {
    Syntax {
        position: usize,
        reason: String,
    },
    UnknownIdentifier {
        name: String,
    },
    Cycle {
        chain: Vec<String>,
    },
    UnknownFunction {
        name: String,
    },
    ArityMismatch {
        name: String,
        expected: usize,
        found: usize,
    },
    DivisionByZero,
    NonFiniteResult,
    InvalidTarget {
        target: String,
        reason: String,
    },
}

impl fmt::Display for ExpressionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExpressionError::Syntax { position, reason } => {
                write!(f, "expression syntax error at byte {position}: {reason}")
            }
            ExpressionError::UnknownIdentifier { name } => {
                write!(f, "unknown parameter identifier {name:?}")
            }
            ExpressionError::Cycle { chain } => {
                write!(f, "parameter dependency cycle: {}", chain.join(" -> "))
            }
            ExpressionError::UnknownFunction { name } => {
                write!(f, "unknown function {name:?}")
            }
            ExpressionError::ArityMismatch {
                name,
                expected,
                found,
            } => write!(
                f,
                "function {name:?} expects {expected} argument(s), found {found}"
            ),
            ExpressionError::DivisionByZero => f.write_str("division by zero"),
            ExpressionError::NonFiniteResult => {
                f.write_str("expression evaluated to a non-finite number")
            }
            ExpressionError::InvalidTarget { target, reason } => {
                write!(f, "invalid binding target {target:?}: {reason}")
            }
        }
    }
}

impl std::error::Error for ExpressionError {}

/// Return whether `name` matches `[A-Za-z_][A-Za-z0-9_]*`.
pub fn is_valid_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Split a binding target like `"h1.width"` or `"h2.constraints[2].value"` into
/// `(record_id, field_path)`.
pub fn parse_binding_target(target: &str) -> Option<(&str, &str)> {
    let (record_id, field_path) = target.split_once('.')?;
    if record_id.is_empty()
        || field_path.is_empty()
        || record_id.chars().any(char::is_whitespace)
        || field_path.chars().any(char::is_whitespace)
    {
        return None;
    }
    Some((record_id, field_path))
}

/// Return whether `path` is a syntactically valid binding field path (e.g. `"width"`,
/// `"constraints[2].value"`, `"points[1][0]"`).
pub(crate) fn is_valid_binding_path(path: &str) -> bool {
    parse_path(path).is_ok()
}

/// Parse an expression string and validate its syntax without evaluating it.
pub(crate) fn validate_syntax(expr: &str) -> Result<(), ExpressionError> {
    let _ = parse_ast(expr)?;
    Ok(())
}

/// Parse `expr` and return the unique variable identifiers it references in first-seen order.
///
/// Built-in constants (`pi`, `PI`) and function names in call position are excluded.
pub fn referenced_identifiers(expr: &str) -> Result<Vec<String>, ExpressionError> {
    let ast = parse_ast(expr)?;
    let mut refs = Vec::new();
    collect_identifiers(&ast, &mut refs);
    Ok(refs)
}

/// Evaluate a single expression string against a map of variable values.
pub fn evaluate_expression(
    expr: &str,
    vars: &BTreeMap<String, f64>,
) -> Result<f64, ExpressionError> {
    let ast = parse_ast(expr)?;
    eval_ast(&ast, vars)
}

/// Evaluate all named parameters in topological dependency order.
///
/// Self-references and multi-parameter dependency cycles are reported as
/// [`ExpressionError::Cycle`].
pub fn evaluate_parameters(
    params: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, f64>, ExpressionError> {
    let mut parsed: BTreeMap<&str, (Expr, Vec<String>)> = BTreeMap::new();
    for (name, expr_src) in params {
        if !is_valid_identifier(name) {
            return Err(ExpressionError::Syntax {
                position: 0,
                reason: format!("invalid parameter identifier {name:?}"),
            });
        }
        let ast = parse_ast(expr_src)?;
        let mut deps = Vec::new();
        collect_identifiers(&ast, &mut deps);
        parsed.insert(name.as_str(), (ast, deps));
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum VisitState {
        Visiting,
        Visited,
    }

    fn visit<'a>(
        name: &'a str,
        parsed: &BTreeMap<&'a str, (Expr, Vec<String>)>,
        state: &mut BTreeMap<&'a str, VisitState>,
        stack: &mut Vec<&'a str>,
        evaluated: &mut BTreeMap<String, f64>,
    ) -> Result<(), ExpressionError> {
        match state.get(name) {
            Some(VisitState::Visited) => return Ok(()),
            Some(VisitState::Visiting) => {
                let start = stack.iter().position(|&n| n == name).unwrap_or(0);
                let mut chain: Vec<String> =
                    stack[start..].iter().map(|s| (*s).to_owned()).collect();
                chain.push(name.to_owned());
                return Err(ExpressionError::Cycle { chain });
            }
            None => {}
        }

        state.insert(name, VisitState::Visiting);
        stack.push(name);

        if let Some((ast, deps)) = parsed.get(name) {
            for dep in deps {
                if let Some((&dep_key, _)) = parsed.get_key_value(dep.as_str()) {
                    visit(dep_key, parsed, state, stack, evaluated)?;
                }
            }
            let value = eval_ast(ast, evaluated)?;
            evaluated.insert(name.to_owned(), value);
        }

        stack.pop();
        state.insert(name, VisitState::Visited);
        Ok(())
    }

    let mut state = BTreeMap::new();
    let mut stack = Vec::new();
    let mut evaluated = BTreeMap::new();

    for &name in parsed.keys() {
        visit(name, &parsed, &mut state, &mut stack, &mut evaluated)?;
    }

    Ok(evaluated)
}

/// Apply a finite scalar `value` into `record.params` at a dot/index path such as
/// `"width"`, `"below"`, `"constraints[2].value"`, or `"points[1][0]"`.
///
/// Missing fields, type mismatches, or out-of-bounds array indices are refused with
/// [`ExpressionError::InvalidTarget`].
pub fn apply_binding(record: &mut Record, path: &str, value: f64) -> Result<(), ExpressionError> {
    if !value.is_finite() {
        return Err(ExpressionError::NonFiniteResult);
    }
    let clean = if value == 0.0 { 0.0 } else { value };
    let number = Number::from_f64(clean).ok_or(ExpressionError::NonFiniteResult)?;
    *binding_slot(record, path)? = Value::Number(number);
    Ok(())
}

pub(crate) fn binding_slot<'a>(
    record: &'a mut Record,
    path: &str,
) -> Result<&'a mut Value, ExpressionError> {
    let segments = parse_path(path)?;

    let mut cursor = &mut record.params;
    for segment in segments {
        cursor = match segment {
            PathSegment::Field(key) => cursor
                .as_object_mut()
                .and_then(|obj| obj.get_mut(key))
                .ok_or_else(|| ExpressionError::InvalidTarget {
                    target: path.to_owned(),
                    reason: format!("missing object field {key:?}"),
                })?,
            PathSegment::Index(idx) => cursor
                .as_array_mut()
                .and_then(|arr| arr.get_mut(idx))
                .ok_or_else(|| ExpressionError::InvalidTarget {
                    target: path.to_owned(),
                    reason: format!("array index {idx} out of bounds or not an array"),
                })?,
        };
    }

    Ok(cursor)
}

// --- Path parsing ---

enum PathSegment<'a> {
    Field(&'a str),
    Index(usize),
}

fn parse_path(path: &str) -> Result<Vec<PathSegment<'_>>, ExpressionError> {
    if path.is_empty() {
        return Err(ExpressionError::InvalidTarget {
            target: path.to_owned(),
            reason: "empty field path".to_owned(),
        });
    }

    let bytes = path.as_bytes();
    let mut pos = 0;
    let mut segments = Vec::new();
    let mut expect_field = true;

    while pos < bytes.len() {
        if expect_field {
            let start = pos;
            while pos < bytes.len() && bytes[pos] != b'.' && bytes[pos] != b'[' {
                if bytes[pos] == b']' || bytes[pos].is_ascii_whitespace() {
                    return Err(ExpressionError::InvalidTarget {
                        target: path.to_owned(),
                        reason: "unexpected character in field name".to_owned(),
                    });
                }
                pos += 1;
            }
            if pos == start {
                return Err(ExpressionError::InvalidTarget {
                    target: path.to_owned(),
                    reason: "expected non-empty field name".to_owned(),
                });
            }
            segments.push(PathSegment::Field(&path[start..pos]));
            expect_field = false;
        } else if bytes[pos] == b'[' {
            pos += 1;
            let start = pos;
            while pos < bytes.len() && bytes[pos] != b']' {
                if !bytes[pos].is_ascii_digit() {
                    return Err(ExpressionError::InvalidTarget {
                        target: path.to_owned(),
                        reason: "array index must be a non-negative integer".to_owned(),
                    });
                }
                pos += 1;
            }
            if pos >= bytes.len() || pos == start {
                return Err(ExpressionError::InvalidTarget {
                    target: path.to_owned(),
                    reason: "malformed or unclosed array index".to_owned(),
                });
            }
            let idx: usize =
                path[start..pos]
                    .parse()
                    .map_err(|_| ExpressionError::InvalidTarget {
                        target: path.to_owned(),
                        reason: "array index out of usize range".to_owned(),
                    })?;
            segments.push(PathSegment::Index(idx));
            pos += 1; // skip ']'
        } else if bytes[pos] == b'.' {
            pos += 1;
            if pos >= bytes.len() {
                return Err(ExpressionError::InvalidTarget {
                    target: path.to_owned(),
                    reason: "trailing dot in field path".to_owned(),
                });
            }
            expect_field = true;
        } else {
            return Err(ExpressionError::InvalidTarget {
                target: path.to_owned(),
                reason: "expected '.' or '[' after array index".to_owned(),
            });
        }
    }

    Ok(segments)
}

// --- Lexer & recursive-descent parser ---

#[derive(Debug, Clone, PartialEq)]
enum TokenKind {
    Number(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
    Comma,
    Eof,
}

#[derive(Debug, Clone)]
struct Token {
    kind: TokenKind,
    position: usize,
}

fn tokenize(input: &str) -> Result<Vec<Token>, ExpressionError> {
    let bytes = input.as_bytes();
    let mut pos = 0;
    let mut tokens = Vec::new();

    while pos < bytes.len() {
        let Some(ch) = input[pos..].chars().next() else {
            break;
        };
        if ch.is_whitespace() {
            pos += ch.len_utf8();
            continue;
        }

        let start = pos;
        match ch {
            '+' => {
                tokens.push(Token {
                    kind: TokenKind::Plus,
                    position: start,
                });
                pos += 1;
            }
            '-' => {
                tokens.push(Token {
                    kind: TokenKind::Minus,
                    position: start,
                });
                pos += 1;
            }
            '*' => {
                tokens.push(Token {
                    kind: TokenKind::Star,
                    position: start,
                });
                pos += 1;
            }
            '/' => {
                tokens.push(Token {
                    kind: TokenKind::Slash,
                    position: start,
                });
                pos += 1;
            }
            '(' => {
                tokens.push(Token {
                    kind: TokenKind::LParen,
                    position: start,
                });
                pos += 1;
            }
            ')' => {
                tokens.push(Token {
                    kind: TokenKind::RParen,
                    position: start,
                });
                pos += 1;
            }
            ',' => {
                tokens.push(Token {
                    kind: TokenKind::Comma,
                    position: start,
                });
                pos += 1;
            }
            c if c.is_ascii_digit() || c == '.' => {
                let mut has_digits = false;
                while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                    has_digits = true;
                    pos += 1;
                }
                if pos < bytes.len() && bytes[pos] == b'.' {
                    pos += 1;
                    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                        has_digits = true;
                        pos += 1;
                    }
                }
                if !has_digits {
                    return Err(ExpressionError::Syntax {
                        position: start,
                        reason: "expected digits in numeric literal".to_owned(),
                    });
                }
                if pos < bytes.len() && (bytes[pos] == b'e' || bytes[pos] == b'E') {
                    pos += 1;
                    if pos < bytes.len() && (bytes[pos] == b'+' || bytes[pos] == b'-') {
                        pos += 1;
                    }
                    let exp_start = pos;
                    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                        pos += 1;
                    }
                    if pos == exp_start {
                        return Err(ExpressionError::Syntax {
                            position: start,
                            reason: "malformed exponent in numeric literal".to_owned(),
                        });
                    }
                }
                if pos < bytes.len() && bytes[pos] == b'.' {
                    return Err(ExpressionError::Syntax {
                        position: pos,
                        reason: "unexpected '.' in numeric literal".to_owned(),
                    });
                }
                let value: f64 =
                    input[start..pos]
                        .parse()
                        .map_err(|_| ExpressionError::Syntax {
                            position: start,
                            reason: format!("invalid numeric literal {:?}", &input[start..pos]),
                        })?;
                if !value.is_finite() {
                    return Err(ExpressionError::NonFiniteResult);
                }
                tokens.push(Token {
                    kind: TokenKind::Number(value),
                    position: start,
                });
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                pos += 1;
                while pos < bytes.len()
                    && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_')
                {
                    pos += 1;
                }
                tokens.push(Token {
                    kind: TokenKind::Ident(input[start..pos].to_owned()),
                    position: start,
                });
            }
            other => {
                return Err(ExpressionError::Syntax {
                    position: start,
                    reason: format!("unexpected character {other:?}"),
                });
            }
        }
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        position: input.len(),
    });
    Ok(tokens)
}

#[derive(Debug, Clone, Copy)]
enum UnaryOp {
    Plus,
    Minus,
}

#[derive(Debug, Clone, Copy)]
enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone)]
enum Expr {
    Number(f64),
    Constant(f64),
    Ident(String),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Call {
        name: String,
        args: Vec<Expr>,
    },
}

/// Maximum recursive nesting depth permitted in `.cadio` parameter expressions.
pub const MAX_EXPR_DEPTH: usize = 128;

struct Parser {
    tokens: Vec<Token>,
    cursor: usize,
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.cursor]
    }

    fn advance(&mut self) -> &Token {
        let tok = &self.tokens[self.cursor];
        if self.cursor + 1 < self.tokens.len() {
            self.cursor += 1;
        }
        tok
    }

    fn check_depth(&self, depth: usize) -> Result<(), ExpressionError> {
        if depth > MAX_EXPR_DEPTH {
            return Err(ExpressionError::Syntax {
                position: self.peek().position,
                reason: format!("expression nesting depth exceeds limit ({MAX_EXPR_DEPTH})"),
            });
        }
        Ok(())
    }

    fn parse_additive(&mut self, depth: usize) -> Result<Expr, ExpressionError> {
        self.check_depth(depth)?;
        let mut left = self.parse_multiplicative(depth)?;
        let mut chain_depth = depth;
        loop {
            let op = match self.peek().kind {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                _ => break,
            };
            chain_depth += 1;
            self.check_depth(chain_depth)?;
            self.advance();
            let right = self.parse_multiplicative(chain_depth)?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self, depth: usize) -> Result<Expr, ExpressionError> {
        self.check_depth(depth)?;
        let mut left = self.parse_unary(depth)?;
        let mut chain_depth = depth;
        loop {
            let op = match self.peek().kind {
                TokenKind::Star => BinaryOp::Mul,
                TokenKind::Slash => BinaryOp::Div,
                _ => break,
            };
            chain_depth += 1;
            self.check_depth(chain_depth)?;
            self.advance();
            let right = self.parse_unary(chain_depth)?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self, depth: usize) -> Result<Expr, ExpressionError> {
        self.check_depth(depth)?;
        match self.peek().kind {
            TokenKind::Plus => {
                self.advance();
                let expr = self.parse_unary(depth + 1)?;
                Ok(Expr::Unary {
                    op: UnaryOp::Plus,
                    expr: Box::new(expr),
                })
            }
            TokenKind::Minus => {
                self.advance();
                let expr = self.parse_unary(depth + 1)?;
                Ok(Expr::Unary {
                    op: UnaryOp::Minus,
                    expr: Box::new(expr),
                })
            }
            _ => self.parse_primary(depth),
        }
    }

    fn parse_primary(&mut self, depth: usize) -> Result<Expr, ExpressionError> {
        self.check_depth(depth)?;
        let tok = self.advance().clone();
        match tok.kind {
            TokenKind::Number(value) => Ok(Expr::Number(value)),
            TokenKind::Ident(name) => {
                if matches!(self.peek().kind, TokenKind::LParen) {
                    self.advance();
                    let mut args = Vec::new();
                    if !matches!(self.peek().kind, TokenKind::RParen) {
                        loop {
                            args.push(self.parse_additive(depth + 1)?);
                            match self.peek().kind {
                                TokenKind::Comma => {
                                    self.advance();
                                }
                                TokenKind::RParen => break,
                                _ => {
                                    let p = self.peek().position;
                                    return Err(ExpressionError::Syntax {
                                        position: p,
                                        reason: "expected ',' or ')' in function call".to_owned(),
                                    });
                                }
                            }
                        }
                    }
                    self.advance();
                    Ok(Expr::Call { name, args })
                } else if name == "pi" || name == "PI" {
                    Ok(Expr::Constant(std::f64::consts::PI))
                } else {
                    Ok(Expr::Ident(name))
                }
            }
            TokenKind::LParen => {
                let inner = self.parse_additive(depth + 1)?;
                if !matches!(self.peek().kind, TokenKind::RParen) {
                    return Err(ExpressionError::Syntax {
                        position: self.peek().position,
                        reason: "expected closing ')'".to_owned(),
                    });
                }
                self.advance();
                Ok(inner)
            }
            _ => Err(ExpressionError::Syntax {
                position: tok.position,
                reason: "expected number, identifier, or '('".to_owned(),
            }),
        }
    }
}

fn parse_ast(input: &str) -> Result<Expr, ExpressionError> {
    let tokens = tokenize(input)?;
    let mut parser = Parser { tokens, cursor: 0 };
    let expr = parser.parse_additive(0)?;
    if !matches!(parser.peek().kind, TokenKind::Eof) {
        return Err(ExpressionError::Syntax {
            position: parser.peek().position,
            reason: "unexpected trailing tokens".to_owned(),
        });
    }
    Ok(expr)
}

fn collect_identifiers(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::Number(_) | Expr::Constant(_) => {}
        Expr::Ident(name) => {
            if !out.contains(name) {
                out.push(name.clone());
            }
        }
        Expr::Unary { expr, .. } => collect_identifiers(expr, out),
        Expr::Binary { left, right, .. } => {
            collect_identifiers(left, out);
            collect_identifiers(right, out);
        }
        Expr::Call { args, .. } => {
            for arg in args {
                collect_identifiers(arg, out);
            }
        }
    }
}

fn check_finite(value: f64) -> Result<f64, ExpressionError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(ExpressionError::NonFiniteResult)
    }
}

fn eval_ast(expr: &Expr, vars: &BTreeMap<String, f64>) -> Result<f64, ExpressionError> {
    eval_ast_depth(expr, vars, 0)
}

fn eval_ast_depth(
    expr: &Expr,
    vars: &BTreeMap<String, f64>,
    depth: usize,
) -> Result<f64, ExpressionError> {
    if depth > MAX_EXPR_DEPTH {
        return Err(ExpressionError::Syntax {
            position: 0,
            reason: format!("expression evaluation depth exceeds limit ({MAX_EXPR_DEPTH})"),
        });
    }
    match expr {
        Expr::Number(value) | Expr::Constant(value) => check_finite(*value),
        Expr::Ident(name) => match vars.get(name) {
            Some(&value) => check_finite(value),
            None => Err(ExpressionError::UnknownIdentifier { name: name.clone() }),
        },
        Expr::Unary { op, expr } => {
            let value = eval_ast_depth(expr, vars, depth + 1)?;
            match op {
                UnaryOp::Plus => check_finite(value),
                UnaryOp::Minus => check_finite(-value),
            }
        }
        Expr::Binary { op, left, right } => {
            let lhs = eval_ast_depth(left, vars, depth + 1)?;
            let rhs = eval_ast_depth(right, vars, depth + 1)?;
            match op {
                BinaryOp::Add => check_finite(lhs + rhs),
                BinaryOp::Sub => check_finite(lhs - rhs),
                BinaryOp::Mul => check_finite(lhs * rhs),
                BinaryOp::Div => {
                    if rhs == 0.0 {
                        Err(ExpressionError::DivisionByZero)
                    } else {
                        check_finite(lhs / rhs)
                    }
                }
            }
        }
        Expr::Call { name, args } => eval_function(name, args, vars, depth + 1),
    }
}

fn eval_function(
    name: &str,
    args: &[Expr],
    vars: &BTreeMap<String, f64>,
    depth: usize,
) -> Result<f64, ExpressionError> {
    let expected = match name {
        "abs" | "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "floor" | "ceil"
        | "round" | "to_rad" | "to_deg" => 1,
        "min" | "max" | "atan2" | "pow" => 2,
        _ => {
            return Err(ExpressionError::UnknownFunction {
                name: name.to_owned(),
            });
        }
    };

    if args.len() != expected {
        return Err(ExpressionError::ArityMismatch {
            name: name.to_owned(),
            expected,
            found: args.len(),
        });
    }

    let result = match expected {
        1 => {
            let x = eval_ast_depth(&args[0], vars, depth)?;
            match name {
                "abs" => x.abs(),
                "sqrt" => x.sqrt(),
                "sin" => x.sin(),
                "cos" => x.cos(),
                "tan" => x.tan(),
                "asin" => x.asin(),
                "acos" => x.acos(),
                "atan" => x.atan(),
                "floor" => x.floor(),
                "ceil" => x.ceil(),
                "round" => x.round(),
                "to_rad" => x.to_radians(),
                "to_deg" => x.to_degrees(),
                _ => unreachable!(),
            }
        }
        2 => {
            let a = eval_ast_depth(&args[0], vars, depth)?;
            let b = eval_ast_depth(&args[1], vars, depth)?;
            match name {
                "min" => a.min(b),
                "max" => a.max(b),
                "atan2" => a.atan2(b),
                "pow" => a.powf(b),
                _ => unreachable!(),
            }
        }
        _ => unreachable!(),
    };

    check_finite(result)
}

#[cfg(test)]
mod depth_tests {
    use super::*;

    #[test]
    fn deeply_nested_expressions_are_rejected_without_stack_overflow() {
        let deep_parens = format!("{}1{}", "(".repeat(256), ")".repeat(256));
        let err = parse_ast(&deep_parens).expect_err("deep parens must be rejected");
        assert!(matches!(err, ExpressionError::Syntax { .. }), "{err}");

        let deep_unary = format!("{}1", "-".repeat(256));
        let err = parse_ast(&deep_unary).expect_err("deep unary must be rejected");
        assert!(matches!(err, ExpressionError::Syntax { .. }), "{err}");

        let deep_calls = format!("{}1{}", "abs(".repeat(256), ")".repeat(256));
        let err = parse_ast(&deep_calls).expect_err("deep calls must be rejected");
        assert!(matches!(err, ExpressionError::Syntax { .. }), "{err}");

        let deep_chain = (0..256).map(|_| "1").collect::<Vec<_>>().join("+");
        let err = parse_ast(&deep_chain).expect_err("deep binary chain must be rejected");
        assert!(matches!(err, ExpressionError::Syntax { .. }), "{err}");

        // Direct eval_ast depth guard rejects artificially constructed deep ASTs.
        let mut ast = Expr::Number(1.0);
        for _ in 0..(MAX_EXPR_DEPTH + 4) {
            ast = Expr::Unary {
                op: UnaryOp::Plus,
                expr: Box::new(ast),
            };
        }
        let err = eval_ast(&ast, &BTreeMap::new()).expect_err("deep AST eval must fail");
        assert!(matches!(err, ExpressionError::Syntax { .. }), "{err}");

        // Valid moderate nesting continues to evaluate normally.
        let ok = format!("{}42{}", "(".repeat(32), ")".repeat(32));
        let parsed = parse_ast(&ok).expect("moderate nesting succeeds");
        assert_eq!(eval_ast(&parsed, &BTreeMap::new()).expect("eval"), 42.0);
    }
}
