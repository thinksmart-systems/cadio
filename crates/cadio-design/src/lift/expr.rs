//! Identifier hygiene, parameter dependency ordering, and Rust expression formatting for [`super::lift_document`].

use super::*;

pub(super) fn strip_part_prefix<'a>(part_name: &str, id: &'a str) -> &'a str {
    id.strip_prefix(part_name)
        .and_then(|rest| rest.strip_prefix('/'))
        .unwrap_or(id)
}

pub(super) fn unique_feature_id(base: &str, used: &mut BTreeSet<String>) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}_{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

// These literals are evaluated again. Use the shortest round-tripping
// decimal and keep integral values typed as floats in the generated Rust.
pub(super) fn fmt_f64(value: f64) -> String {
    let mut text = if value == 0.0 { 0.0 } else { value }.to_string();
    if !text.contains('.') {
        text.push_str(".0");
    }
    text
}

pub(super) fn rust_str(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

pub(super) fn format_fillet_radius_law(law: &FilletRadiusLaw) -> String {
    match law {
        FilletRadiusLaw::Linear { r0, r1 } => {
            format!(
                "FilletRadiusLaw::Linear {{ r0: {}, r1: {} }}",
                fmt_f64(*r0),
                fmt_f64(*r1)
            )
        }
        FilletRadiusLaw::Smooth { r0, r1 } => {
            format!(
                "FilletRadiusLaw::Smooth {{ r0: {}, r1: {} }}",
                fmt_f64(*r0),
                fmt_f64(*r1)
            )
        }
        FilletRadiusLaw::Table { samples } => {
            let items = samples
                .iter()
                .map(|(s, r)| format!("({}, {})", fmt_f64(*s), fmt_f64(*r)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("FilletRadiusLaw::Table {{ samples: vec![{items}] }}")
        }
    }
}

pub(super) fn format_sweep_law(law: &SweepLaw) -> String {
    match law {
        SweepLaw::Constant { value } => {
            format!("SweepLaw::Constant {{ value: {} }}", fmt_f64(*value))
        }
        SweepLaw::Linear { start, end } => {
            format!(
                "SweepLaw::Linear {{ start: {}, end: {} }}",
                fmt_f64(*start),
                fmt_f64(*end)
            )
        }
        SweepLaw::SmoothStep { start, end } => {
            format!(
                "SweepLaw::SmoothStep {{ start: {}, end: {} }}",
                fmt_f64(*start),
                fmt_f64(*end)
            )
        }
        SweepLaw::PiecewiseLinear { knots } => {
            let items = knots
                .iter()
                .map(|(s, v)| format!("({}, {})", fmt_f64(*s), fmt_f64(*v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("SweepLaw::PiecewiseLinear {{ knots: vec![{items}] }}")
        }
        SweepLaw::CubicSpline { knots } => {
            let items = knots
                .iter()
                .map(|(s, v)| format!("({}, {})", fmt_f64(*s), fmt_f64(*v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("SweepLaw::CubicSpline {{ knots: vec![{items}] }}")
        }
    }
}

pub(super) fn format_vertex_edge_setback(spec: &VertexEdgeSetbackParam) -> String {
    format!(
        "VertexEdgeSetbackParam {{ edge: {}, radius: {}, setback: {} }}",
        spec.edge,
        fmt_f64(spec.radius),
        fmt_f64(spec.setback)
    )
}

pub(super) fn format_partition_keep_mode(keep: &PartitionKeepMode) -> String {
    match keep {
        PartitionKeepMode::AllVolumes => "PartitionKeepMode::AllVolumes".to_owned(),
        PartitionKeepMode::OnlyVolumes => "PartitionKeepMode::OnlyVolumes".to_owned(),
        PartitionKeepMode::Sheets => "PartitionKeepMode::Sheets".to_owned(),
        PartitionKeepMode::Wires => "PartitionKeepMode::Wires".to_owned(),
        PartitionKeepMode::KeepOrigins { indices } => {
            let items = indices
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            format!("PartitionKeepMode::KeepOrigins {{ indices: vec![{items}] }}")
        }
        PartitionKeepMode::ExcludeOrigins { indices } => {
            let items = indices
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            format!("PartitionKeepMode::ExcludeOrigins {{ indices: vec![{items}] }}")
        }
    }
}

pub(super) fn opt_str_ref(value: Option<&str>) -> String {
    match value {
        Some(text) => format!("Some({})", rust_str(text)),
        None => "None".to_owned(),
    }
}

#[cfg(feature = "std-fs")]
pub(super) fn sanitize_package(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert_str(0, "p_");
    }
    out
}

pub(super) fn sanitize_ident(raw: &str, fallback: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_owned();
    let mut ident = if trimmed.is_empty() {
        fallback.to_owned()
    } else if trimmed.as_bytes()[0].is_ascii_digit() {
        format!("_{trimmed}")
    } else {
        trimmed
    };
    if matches!(
        ident.as_str(),
        "as" | "break"
            | "const"
            | "continue"
            | "crate"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
    ) {
        ident.push_str("_part");
    }
    ident
}

pub(super) fn unique_ident(base: &str, used: &mut BTreeSet<String>) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{base}_{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

pub(super) struct LiftContext<'a> {
    pub(super) units: cadio_model::Unit,
    pub(super) pattern_seeds: BTreeMap<usize, (usize, &'a Record)>,
    pub(super) definitions: BTreeMap<String, Option<String>>,
    pub(super) final_parts: BTreeMap<String, String>,
    pub(super) bindings_by_record: BTreeMap<&'a str, BTreeMap<&'a str, &'a str>>,
    pub(super) flat_assembly_bind: Option<Result<(), String>>,
}

impl<'a> LiftContext<'a> {
    pub(super) fn new(document: &'a Document) -> Self {
        let mut bindings_by_record: BTreeMap<&'a str, BTreeMap<&'a str, &'a str>> = BTreeMap::new();
        for (target, expr) in &document.bindings {
            if let Some((record_id, field_path)) = cadio_model::parse_binding_target(target) {
                bindings_by_record
                    .entry(record_id)
                    .or_default()
                    .insert(field_path, expr.as_str());
            }
        }
        Self {
            units: document.units,
            pattern_seeds: pattern::seeds(document),
            bindings_by_record,
            definitions: BTreeMap::new(),
            final_parts: BTreeMap::new(),
            flat_assembly_bind: None,
        }
    }
}

pub(super) fn topological_param_order(params: &BTreeMap<String, String>) -> Vec<&str> {
    if params.is_empty() {
        return Vec::new();
    }
    let mut in_degree: BTreeMap<&str, usize> = BTreeMap::new();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (name, expr) in params {
        let deps: Vec<&str> = cadio_model::referenced_identifiers(expr)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|dep| {
                params
                    .get_key_value(dep.as_str())
                    .map(|(k, _)| k.as_str())
                    .filter(|&k| k != name.as_str())
            })
            .collect();
        in_degree.insert(name.as_str(), deps.len());
        for dep in deps {
            dependents.entry(dep).or_default().push(name.as_str());
        }
    }

    let mut ready: BTreeSet<&str> = in_degree
        .iter()
        .filter_map(|(&name, &deg)| (deg == 0).then_some(name))
        .collect();
    let mut order = Vec::with_capacity(params.len());
    let mut emitted = BTreeSet::new();
    while let Some(&next) = ready.iter().next() {
        ready.remove(next);
        if !emitted.insert(next) {
            continue;
        }
        order.push(next);
        if let Some(children) = dependents.get(next) {
            for &child in children {
                if let Some(deg) = in_degree.get_mut(child) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.insert(child);
                    }
                }
            }
        }
    }
    for name in params.keys() {
        if emitted.insert(name.as_str()) {
            order.push(name.as_str());
        }
    }
    order
}

pub(super) fn part_record_ids<'a>(items: &[(usize, &'a Record, String)]) -> BTreeSet<&'a str> {
    items.iter().map(|(_, r, _)| r.id.as_str()).collect()
}

pub(super) fn referenced_params_for_records<'a>(
    document: &'a Document,
    record_ids: &BTreeSet<&str>,
) -> BTreeSet<&'a str> {
    needed_parameters(
        document,
        document.bindings.iter().filter_map(|(target, expr)| {
            let (id, _) = cadio_model::parse_binding_target(target)?;
            record_ids.contains(id).then_some(expr.as_str())
        }),
    )
}

pub(super) fn needed_parameters<'a>(
    document: &'a Document,
    expressions: impl Iterator<Item = &'a str>,
) -> BTreeSet<&'a str> {
    let mut needed = BTreeSet::new();
    let mut queue: Vec<_> = expressions.collect();
    while let Some(expr) = queue.pop() {
        for ident in cadio_model::referenced_identifiers(expr).unwrap_or_default() {
            if let Some((key, value)) = document.parameters.get_key_value(&ident)
                && needed.insert(key.as_str())
            {
                queue.push(value.as_str());
            }
        }
    }
    needed
}

pub(super) fn partition_parameters<'a>(
    document: &'a Document,
    param_order: &[&'a str],
    part_order: &[String],
    part_records: &'a BTreeMap<String, Vec<(usize, &'a Record, String)>>,
    assembly_records: &[(usize, &'a Record)],
) -> BTreeMap<&'a str, Vec<&'a str>> {
    let mut by_part: BTreeMap<&'a str, Vec<&'a str>> = BTreeMap::new();
    if param_order.is_empty() {
        return by_part;
    }
    if part_order.len() == 1 && assembly_records.is_empty() {
        if let Some(part_name) = part_order.first()
            && let Some((key, _)) = part_records.get_key_value(part_name)
        {
            by_part.insert(key.as_str(), param_order.to_vec());
        }
        return by_part;
    }

    let mut claimed: BTreeSet<&'a str> = BTreeSet::new();
    for part_name in part_order {
        let Some((key, items)) = part_records.get_key_value(part_name) else {
            continue;
        };
        let ids = part_record_ids(items);
        let needed = referenced_params_for_records(document, &ids);
        let ordered: Vec<&'a str> = param_order
            .iter()
            .copied()
            .filter(|name| needed.contains(name))
            .collect();
        claimed.extend(ordered.iter().copied());
        by_part.insert(key.as_str(), ordered);
    }

    let asm_ids: BTreeSet<&str> = assembly_records
        .iter()
        .map(|(_, r)| r.id.as_str())
        .collect();
    let asm_needed = referenced_params_for_records(document, &asm_ids);
    claimed.extend(asm_needed);

    if claimed.len() < param_order.len()
        && let Some(first_part) = part_order.first()
        && let Some((key, _)) = part_records.get_key_value(first_part)
    {
        let merged: Vec<&'a str> = param_order
            .iter()
            .copied()
            .filter(|name| {
                !claimed.contains(name)
                    || by_part
                        .get(key.as_str())
                        .is_some_and(|list| list.contains(name))
            })
            .collect();
        by_part.insert(key.as_str(), merged);
    }

    by_part
}

pub(super) fn has_unused_params(
    document: &Document,
    let_names: &[&str],
    record_ids: &BTreeSet<&str>,
) -> bool {
    if let_names.is_empty() {
        return false;
    }
    let mut used = BTreeSet::new();
    for (target, expr) in &document.bindings {
        if let Some((rec_id, _)) = cadio_model::parse_binding_target(target)
            && record_ids.contains(rec_id)
        {
            for ident in cadio_model::referenced_identifiers(expr).unwrap_or_default() {
                used.insert(ident);
            }
        }
    }
    for &name in let_names {
        if let Some(expr) = document.parameters.get(name) {
            for ident in cadio_model::referenced_identifiers(expr).unwrap_or_default() {
                used.insert(ident);
            }
        }
    }
    let_names.iter().any(|&name| !used.contains(name))
}

pub(super) fn emit_param_decls(
    w: &mut SourceWriter,
    params: &BTreeMap<String, String>,
    ordered_names: &[&str],
) {
    for &name in ordered_names {
        let Some(expr) = params.get(name) else {
            continue;
        };
        w.push_str(&format!("    let {name}: f64 = "));
        if let Some(value) = parse_single_float_literal(expr) {
            w.push_num(value, usize::MAX, name);
        } else {
            w.push_str(&format_rust_expr(expr));
        }
        w.push_line(";");
    }
}

pub(super) fn parse_single_float_literal(expr: &str) -> Option<f64> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return None;
    }
    let rest = trimmed.strip_prefix('-').unwrap_or(trimmed);
    let first = *rest.as_bytes().first()?;
    if !first.is_ascii_digit() && first != b'.' {
        return None;
    }
    if !rest
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'))
    {
        return None;
    }
    let value: f64 = trimmed.parse().ok()?;
    if value.is_finite() {
        Some(if value == 0.0 { 0.0 } else { value })
    } else {
        None
    }
}

pub(super) fn format_rust_expr(expr: &str) -> String {
    let Ok(tokens) = lex_expr(expr) else {
        return expr.trim().to_owned();
    };
    let mut parser = ExprPrinterParser { tokens, cursor: 0 };
    let Ok(ast) = parser.parse_additive() else {
        return expr.trim().to_owned();
    };
    if !matches!(parser.peek(), ExprToken::Eof) {
        return expr.trim().to_owned();
    }
    render_rust_expr(&ast, 0)
}

#[derive(Clone, Debug)]
enum ExprToken {
    Number(String),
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

pub(super) fn format_num_token(raw: &str) -> String {
    if !raw.contains('.') && !raw.contains('e') && !raw.contains('E') {
        return format!("{raw}.0");
    }
    let mut out = raw.to_owned();
    if out.starts_with('.') {
        out.insert(0, '0');
    }
    if out.ends_with('.') {
        out.push('0');
    }
    if let Some(pos) = out.find(".e").or_else(|| out.find(".E")) {
        out.insert(pos + 1, '0');
    }
    out
}

fn lex_expr(input: &str) -> Result<Vec<ExprToken>, ()> {
    let bytes = input.as_bytes();
    let mut pos = 0;
    let mut tokens = Vec::new();
    while pos < bytes.len() {
        let ch = input[pos..].chars().next().ok_or(())?;
        if ch.is_whitespace() {
            pos += ch.len_utf8();
            continue;
        }
        let start = pos;
        match ch {
            '+' => {
                tokens.push(ExprToken::Plus);
                pos += 1;
            }
            '-' => {
                tokens.push(ExprToken::Minus);
                pos += 1;
            }
            '*' => {
                tokens.push(ExprToken::Star);
                pos += 1;
            }
            '/' => {
                tokens.push(ExprToken::Slash);
                pos += 1;
            }
            '(' => {
                tokens.push(ExprToken::LParen);
                pos += 1;
            }
            ')' => {
                tokens.push(ExprToken::RParen);
                pos += 1;
            }
            ',' => {
                tokens.push(ExprToken::Comma);
                pos += 1;
            }
            c if c.is_ascii_digit() || c == '.' => {
                while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                    pos += 1;
                }
                if pos < bytes.len() && bytes[pos] == b'.' {
                    pos += 1;
                    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                        pos += 1;
                    }
                }
                if pos < bytes.len() && (bytes[pos] == b'e' || bytes[pos] == b'E') {
                    pos += 1;
                    if pos < bytes.len() && (bytes[pos] == b'+' || bytes[pos] == b'-') {
                        pos += 1;
                    }
                    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                        pos += 1;
                    }
                }
                tokens.push(ExprToken::Number(format_num_token(&input[start..pos])));
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                pos += 1;
                while pos < bytes.len()
                    && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_')
                {
                    pos += 1;
                }
                tokens.push(ExprToken::Ident(input[start..pos].to_owned()));
            }
            _ => return Err(()),
        }
    }
    tokens.push(ExprToken::Eof);
    Ok(tokens)
}

#[derive(Clone, Debug)]
enum RustExpr {
    Number(String),
    Ident(String),
    Neg(Box<RustExpr>),
    Group(Box<RustExpr>),
    Binary {
        op: char,
        left: Box<RustExpr>,
        right: Box<RustExpr>,
    },
    Call {
        name: String,
        args: Vec<RustExpr>,
    },
}

struct ExprPrinterParser {
    tokens: Vec<ExprToken>,
    cursor: usize,
}

impl ExprPrinterParser {
    fn peek(&self) -> &ExprToken {
        &self.tokens[self.cursor]
    }

    fn advance(&mut self) -> ExprToken {
        let tok = self.tokens[self.cursor].clone();
        if self.cursor + 1 < self.tokens.len() {
            self.cursor += 1;
        }
        tok
    }

    fn parse_additive(&mut self) -> Result<RustExpr, ()> {
        let mut left = self.parse_multiplicative()?;
        loop {
            let op = match self.peek() {
                ExprToken::Plus => '+',
                ExprToken::Minus => '-',
                _ => break,
            };
            self.advance();
            let right = self.parse_multiplicative()?;
            left = RustExpr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<RustExpr, ()> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                ExprToken::Star => '*',
                ExprToken::Slash => '/',
                _ => break,
            };
            self.advance();
            let right = self.parse_unary()?;
            left = RustExpr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<RustExpr, ()> {
        match self.peek() {
            ExprToken::Plus => {
                self.advance();
                self.parse_unary()
            }
            ExprToken::Minus => {
                self.advance();
                Ok(RustExpr::Neg(Box::new(self.parse_unary()?)))
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<RustExpr, ()> {
        match self.advance() {
            ExprToken::Number(lit) => Ok(RustExpr::Number(lit)),
            ExprToken::Ident(name) => {
                if matches!(self.peek(), ExprToken::LParen) {
                    self.advance();
                    let mut args = Vec::new();
                    if !matches!(self.peek(), ExprToken::RParen) {
                        loop {
                            args.push(self.parse_additive()?);
                            match self.peek() {
                                ExprToken::Comma => {
                                    self.advance();
                                }
                                ExprToken::RParen => break,
                                _ => return Err(()),
                            }
                        }
                    }
                    self.advance();
                    Ok(RustExpr::Call { name, args })
                } else {
                    Ok(RustExpr::Ident(name))
                }
            }
            ExprToken::LParen => {
                let inner = self.parse_additive()?;
                if !matches!(self.peek(), ExprToken::RParen) {
                    return Err(());
                }
                self.advance();
                Ok(RustExpr::Group(Box::new(inner)))
            }
            _ => Err(()),
        }
    }
}

fn render_rust_expr(expr: &RustExpr, parent_prec: u8) -> String {
    match expr {
        RustExpr::Number(lit) => lit.clone(),
        RustExpr::Ident(name) => {
            if name == "pi" || name == "PI" {
                "std::f64::consts::PI".to_owned()
            } else {
                name.clone()
            }
        }
        RustExpr::Group(inner) => format!("({})", render_rust_expr(inner, 0)),
        RustExpr::Neg(inner) => match inner.as_ref() {
            RustExpr::Number(_) | RustExpr::Ident(_) | RustExpr::Call { .. } => {
                format!("-{}", render_rust_expr(inner, 3))
            }
            _ => format!("-({})", render_rust_expr(inner, 0)),
        },
        RustExpr::Binary { op, left, right } => {
            let prec = match op {
                '+' | '-' => 1,
                '*' | '/' => 2,
                _ => 0,
            };
            let lhs = render_rust_expr(left, prec);
            let rhs_prec = if *op == '-' || *op == '/' {
                prec + 1
            } else {
                prec
            };
            let rhs = render_rust_expr(right, rhs_prec);
            let joined = format!("{lhs} {op} {rhs}");
            if prec < parent_prec {
                format!("({joined})")
            } else {
                joined
            }
        }
        RustExpr::Call { name, args } => {
            let fn_name = match name.as_str() {
                "to_rad" => "f64::to_radians".to_owned(),
                "to_deg" => "f64::to_degrees".to_owned(),
                "pow" => "f64::powf".to_owned(),
                "abs" | "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "floor"
                | "ceil" | "round" | "min" | "max" | "atan2" => format!("f64::{name}"),
                _ => name.clone(),
            };
            let rendered_args: Vec<String> =
                args.iter().map(|arg| render_rust_expr(arg, 0)).collect();
            format!("{fn_name}({})", rendered_args.join(", "))
        }
    }
}
