//! First-class open-source `.rs` DSL Custom Feature Package loader and evaluator.
//!
//! A `.rs` DSL feature package is a readable, diffable, Agent-editable Rust source file
//! declaring `//! @cadio-feature` metadata and `@param` typed schema descriptors alongside
//! standard `cadio-design` Rust DSL code. It evaluates directly through
//! [`cadio_design::eval_rust_dsl`] with zero compile step and zero opaque binaries.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{Record, SourceLocation, evaluate_expression, referenced_identifiers};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::abi::{
    MAX_DSL_SOURCE_BYTES, MAX_PACKAGE_OPS, PackageParamKind, PackageParamSchema, PackageSchema,
    PluginError, WASM_ABI_VERSION, is_allowed_package_command, scoped_id,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompareOp {
    Ge,
    Le,
    Gt,
    Lt,
    Eq,
    Ne,
}

/// Declarative cross-parameter geometric invariant parsed from `//! @require ...`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DslConstraint {
    guard: Option<(String, bool)>,
    lhs: String,
    op: CompareOp,
    rhs: String,
    message: String,
}

/// Validated open-source `.rs` DSL custom feature package cached in [`super::CustomFeaturePluginHost`].
#[derive(Clone, Debug)]
pub struct DslFeaturePackage {
    pub schema: PackageSchema,
    pub source: String,
    pub sha256: String,
    constraints: Vec<DslConstraint>,
}

impl DslFeaturePackage {
    /// Parse, statically audit, validate metadata & parameter schema, and dry-run default
    /// evaluation of a `.rs` custom feature package source string.
    pub fn from_source(source: &str) -> Result<Self, PluginError> {
        let pkg = Self::parse_and_validate_without_dry_run(source)?;

        // Dry-run default parameters upfront so broken external DSL packages refuse cleanly on registration.
        let defaults = pkg
            .schema
            .to_custom_feature_schema()
            .validate_params(&json!({}))
            .map_err(|err| PluginError::InvalidSchema(err.to_string()))?;
        let _ = pkg.lower("__validate__", &defaults)?;
        Ok(pkg)
    }

    /// Parse and validate a compile-time bundled official `.rs` package without running an eager
    /// `eval_rust_dsl` dry-run during cold startup (`Session::new()`). All bundled packages are
    /// exhaustively verified by integration tests and still execute full validation on `lower()`.
    pub(crate) fn from_bundled_source(source: &str) -> Result<Self, PluginError> {
        Self::parse_and_validate_without_dry_run(source)
    }

    fn parse_and_validate_without_dry_run(source: &str) -> Result<Self, PluginError> {
        if source.len() > MAX_DSL_SOURCE_BYTES {
            return Err(PluginError::InvalidDslPackage(format!(
                "DSL package source size {} bytes exceeds limit {MAX_DSL_SOURCE_BYTES} bytes",
                source.len()
            )));
        }
        validate_dsl_source_safety(source)?;
        let (schema, constraints) = parse_dsl_header_schema(source)?;
        schema.validate()?;
        validate_constraints(&schema, &constraints)?;

        let sha256 = sha256_hex(source.as_bytes());
        Ok(Self {
            schema,
            source: source.to_owned(),
            sha256,
            constraints,
        })
    }

    /// Validate `params` against this package's `@param` bounds and `@require` geometric
    /// invariants (coercing integral JSON floats for `count` parameters), returning the
    /// specialized `.rs` source text in a single linear pass.
    pub fn validate_and_specialize(&self, params: &Value) -> Result<String, PluginError> {
        let coerced = coerce_schema_overrides(&self.schema, params, false)?;
        let validated = self
            .schema
            .to_custom_feature_schema()
            .validate_params(&coerced)
            .map_err(|err| PluginError::InvalidSchema(err.to_string()))?;
        enforce_constraints(&self.schema, &self.constraints, &validated)?;
        specialize_dsl_source(&self.source, &self.schema, &validated)
    }

    /// Validate `overrides` against this package's `@param` bounds and `@require` geometric
    /// invariants while **preserving** the current `const` values already embedded in `self.source`
    /// for any unspecified parameter (rather than resetting omitted fields back to header defaults).
    ///
    /// Integral numeric overrides for `count` parameters (e.g. `6.0` from URL query or JSON float
    /// parsing) are converted to exact JSON integers before schema validation, while fractional
    /// values (`6.5`) are still rejected.
    pub fn validate_and_specialize_preserving_current(
        &self,
        overrides: &Value,
    ) -> Result<String, PluginError> {
        let has_overrides = overrides.as_object().is_some_and(|obj| !obj.is_empty());
        let merged = coerce_schema_overrides(&self.schema, overrides, true)?;
        let mut base = extract_current_const_values(&self.source, &self.schema);
        if let Some(obj) = merged.as_object() {
            for (k, v) in obj {
                base.insert(k.clone(), v.clone());
            }
        }
        let validated = self
            .schema
            .to_custom_feature_schema()
            .validate_params(&Value::Object(base))
            .map_err(|err| PluginError::InvalidSchema(err.to_string()))?;
        enforce_constraints(&self.schema, &self.constraints, &validated)?;
        if !has_overrides {
            return Ok(self.source.clone());
        }
        specialize_dsl_source(&self.source, &self.schema, &validated)
    }

    /// Substitute validated parameters into the `.rs` source, evaluate via `cadio_design`,
    /// verify the pure-modeling command allowlist, and return scoped [`Record`] entries.
    pub fn lower(
        &self,
        instance_id: &str,
        params: &BTreeMap<String, Value>,
    ) -> Result<Vec<Record>, PluginError> {
        enforce_constraints(&self.schema, &self.constraints, params)?;
        let specialized = specialize_dsl_source(&self.source, &self.schema, params)?;
        let evaluated = cadio_design::eval_rust_dsl(&specialized)
            .map_err(|err| PluginError::DslEvaluation(err.to_string()))?;

        let mut doc = evaluated.document;
        if doc.program.is_empty() {
            return Err(PluginError::InvalidRecipe(
                "DSL feature package produced zero modeling records".to_owned(),
            ));
        }
        if doc.program.len() > MAX_PACKAGE_OPS {
            return Err(PluginError::InvalidRecipe(format!(
                "DSL feature package emitted {} records (max {MAX_PACKAGE_OPS})",
                doc.program.len()
            )));
        }
        if !doc.links.is_empty() {
            return Err(PluginError::InvalidRecipe(
                "DSL feature packages cannot declare external document links".to_owned(),
            ));
        }

        // Resolve all parameter/binding expressions into concrete finite literals before scoping.
        let _ = doc
            .evaluate_parameters()
            .map_err(|err| PluginError::DslEvaluation(err.to_string()))?;
        let _ = doc
            .resolve_bindings()
            .map_err(|err| PluginError::DslEvaluation(err.to_string()))?;

        // Build deterministic old_id -> `{instance_id}__{local}` rewrite map.
        let mut id_map: BTreeMap<String, String> = BTreeMap::new();
        let mut used_local: BTreeSet<String> = BTreeSet::new();
        for (idx, rec) in doc.program.iter().enumerate() {
            if !is_allowed_package_command(&rec.command) {
                return Err(PluginError::InvalidRecipe(format!(
                    "disallowed command `{}` inside DSL feature package `{}`",
                    rec.command, self.schema.type_id
                )));
            }
            let base_local = rec
                .id
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("op");
            let mut local = base_local.to_owned();
            if !used_local.insert(local.clone()) {
                let mut suffix = idx;
                loop {
                    let candidate = format!("{base_local}_{suffix}");
                    if used_local.insert(candidate.clone()) {
                        local = candidate;
                        break;
                    }
                    suffix += 1;
                }
            }
            id_map.insert(rec.id.clone(), scoped_id(instance_id, &local));
        }

        let mut records = Vec::with_capacity(doc.program.len());
        for mut rec in doc.program {
            let new_id = id_map
                .get(&rec.id)
                .cloned()
                .unwrap_or_else(|| scoped_id(instance_id, &rec.id));
            rec.id = new_id;
            rewrite_ids_in_value(&mut rec.params, &id_map);
            for ids in rec.resolved.values_mut() {
                for entry in ids.iter_mut() {
                    if let Some(mapped) = id_map.get(entry.as_str()) {
                        *entry = mapped.clone();
                    }
                }
            }
            rec.at = Some(SourceLocation::new(
                format!("dsl:{}", self.schema.type_id),
                1,
            ));
            records.push(rec);
        }
        Ok(records)
    }
}

fn parse_dsl_header_schema(
    source: &str,
) -> Result<(PackageSchema, Vec<DslConstraint>), PluginError> {
    let mut saw_marker = false;
    let mut type_id = None;
    let mut version = None;
    let mut display_name = None;
    let mut category = None;
    let mut summary = None;
    let mut params = Vec::new();
    let mut constraints = Vec::new();

    for (line_idx, raw_line) in source.lines().enumerate() {
        let trimmed = raw_line.trim();
        let Some(comment) = trimmed.strip_prefix("//!") else {
            if !trimmed.is_empty() && !trimmed.starts_with("//") {
                break;
            }
            continue;
        };
        let body = comment.trim();
        if body.is_empty() {
            continue;
        }
        if body == "@cadio-feature" {
            saw_marker = true;
            continue;
        }
        if !saw_marker {
            continue;
        }
        if let Some(rest) = body.strip_prefix("@param") {
            let param = parse_param_line(rest.trim(), line_idx + 1)?;
            params.push(param);
            continue;
        }
        if let Some(rest) = body.strip_prefix("@require") {
            let constraint = parse_require_line(rest.trim(), line_idx + 1)?;
            constraints.push(constraint);
            continue;
        }
        if let Some((key, val)) = body.split_once(':') {
            let key = key.trim();
            let val = val.trim();
            match key {
                "type_id" => type_id = Some(val.to_owned()),
                "version" => version = Some(val.to_owned()),
                "display_name" => display_name = Some(val.to_owned()),
                "category" => category = Some(val.to_owned()),
                "summary" => summary = Some(val.to_owned()),
                other => {
                    return Err(PluginError::InvalidDslPackage(format!(
                        "line {}: unknown @cadio-feature header key `{other}`",
                        line_idx + 1
                    )));
                }
            }
        }
    }

    if !saw_marker {
        return Err(PluginError::InvalidDslPackage(
            "missing `//! @cadio-feature` header block at top of .rs package".to_owned(),
        ));
    }

    let type_id = type_id
        .ok_or_else(|| PluginError::InvalidDslPackage("missing `type_id:` in header".to_owned()))?;
    let version = version.unwrap_or_else(|| "1.0.0".to_owned());
    let display_name = display_name.ok_or_else(|| {
        PluginError::InvalidDslPackage("missing `display_name:` in header".to_owned())
    })?;
    let category = category.unwrap_or_else(|| "custom".to_owned());
    let summary = summary.unwrap_or_else(|| display_name.clone());

    // If no explicit `@param` directives were provided, synthesize typed parameters from
    // `#[param(range = ...)]` declarations parsed by `cadio_design::eval_rust_dsl`.
    if params.is_empty() {
        let probe = cadio_design::eval_rust_dsl(source)
            .map_err(|err| PluginError::DslEvaluation(err.to_string()))?;
        for decl in probe.declared_params {
            let kind = if decl.is_integer {
                PackageParamKind::Count
            } else if decl.unit == "°" {
                PackageParamKind::Angle
            } else {
                PackageParamKind::Length
            };
            let default = if decl.is_integer {
                json!(decl.value.round() as i64)
            } else {
                json!(decl.value)
            };
            let unit = if decl.unit.is_empty() {
                None
            } else if decl.unit == "°" {
                Some("deg".to_owned())
            } else {
                Some(decl.unit)
            };
            params.push(PackageParamSchema {
                label: title_case_param(&decl.name),
                id: decl.name,
                kind,
                min: decl.range.map(|(lo, _)| lo),
                max: decl.range.map(|(_, hi)| hi),
                default,
                unit,
                description: None,
            });
        }
    }

    Ok((
        PackageSchema {
            abi_version: WASM_ABI_VERSION,
            type_id,
            version,
            display_name,
            category,
            summary,
            params,
        },
        constraints,
    ))
}

fn parse_require_line(line: &str, line_no: usize) -> Result<DslConstraint, PluginError> {
    let Some((expr_part, msg_part)) = line.split_once('|') else {
        return Err(PluginError::InvalidDslPackage(format!(
            "line {line_no}: @require must have `<expr> <op> <expr> | <reason>`"
        )));
    };
    let message = msg_part.trim();
    if message.is_empty() {
        return Err(PluginError::InvalidDslPackage(format!(
            "line {line_no}: @require refusal message must not be empty"
        )));
    }

    let mut expr = expr_part.trim();
    let mut guard = None;
    if let Some(after_if) = expr.strip_prefix("if ") {
        let Some((guard_raw, rest)) = after_if.split_once(':') else {
            return Err(PluginError::InvalidDslPackage(format!(
                "line {line_no}: @require `if <bool_param>:` guard is missing `:`"
            )));
        };
        let guard_trimmed = guard_raw.trim();
        let (param_name, expected) = match guard_trimmed.strip_prefix('!') {
            Some(negated) => (negated.trim(), false),
            None => (guard_trimmed, true),
        };
        if param_name.is_empty() {
            return Err(PluginError::InvalidDslPackage(format!(
                "line {line_no}: @require guard parameter name must not be empty"
            )));
        }
        guard = Some((param_name.to_owned(), expected));
        expr = rest.trim();
    }

    let operators = [
        (">=", CompareOp::Ge),
        ("<=", CompareOp::Le),
        ("==", CompareOp::Eq),
        ("!=", CompareOp::Ne),
        (">", CompareOp::Gt),
        ("<", CompareOp::Lt),
    ];
    let found = operators
        .into_iter()
        .find_map(|(tok, op)| expr.split_once(tok).map(|(l, r)| (l.trim(), op, r.trim())));
    let Some((lhs, op, rhs)) = found else {
        return Err(PluginError::InvalidDslPackage(format!(
            "line {line_no}: @require `{expr}` must contain a comparison operator (>=, <=, >, <, ==, !=)"
        )));
    };
    if lhs.is_empty() || rhs.is_empty() {
        return Err(PluginError::InvalidDslPackage(format!(
            "line {line_no}: @require comparison requires non-empty left and right expressions"
        )));
    }

    Ok(DslConstraint {
        guard,
        lhs: lhs.to_owned(),
        op,
        rhs: rhs.to_owned(),
        message: message.to_owned(),
    })
}

fn validate_constraints(
    schema: &PackageSchema,
    constraints: &[DslConstraint],
) -> Result<(), PluginError> {
    let param_kinds: BTreeMap<&str, PackageParamKind> = schema
        .params
        .iter()
        .map(|p| (p.id.as_str(), p.kind))
        .collect();
    for c in constraints {
        if let Some((guard_id, _)) = &c.guard {
            match param_kinds.get(guard_id.as_str()) {
                Some(PackageParamKind::Bool) => {}
                Some(_) => {
                    return Err(PluginError::InvalidDslPackage(format!(
                        "@require guard `{guard_id}` must reference a bool parameter"
                    )));
                }
                None => {
                    return Err(PluginError::InvalidDslPackage(format!(
                        "@require guard references unknown parameter `{guard_id}`"
                    )));
                }
            }
        }
        for side in [&c.lhs, &c.rhs] {
            let ids = referenced_identifiers(side).map_err(|err| {
                PluginError::InvalidDslPackage(format!(
                    "invalid @require expression `{side}`: {err}"
                ))
            })?;
            for id in ids {
                if !param_kinds.contains_key(id.as_str()) {
                    return Err(PluginError::InvalidDslPackage(format!(
                        "@require expression `{side}` references unknown parameter `{id}`"
                    )));
                }
            }
            validate_expr_calls(side)?;
        }
    }
    Ok(())
}

/// Structurally validate all function names and call arities inside a parsed `@require`
/// expression without evaluating it numerically (leaving numeric domain checks to active guards).
fn validate_expr_calls(expr: &str) -> Result<(), PluginError> {
    let bytes = expr.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let is_ident_start = (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_')
            && (i == 0 || !(bytes[i - 1].is_ascii_digit() || bytes[i - 1] == b'.'));
        if !is_ident_start {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
            i += 1;
        }
        let name = &expr[start..i];
        let mut look = i;
        while look < bytes.len() && bytes[look].is_ascii_whitespace() {
            look += 1;
        }
        if look >= bytes.len() || bytes[look] != b'(' {
            continue;
        }
        let expected = match name {
            "abs" | "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "floor"
            | "ceil" | "round" | "to_rad" | "to_deg" => 1,
            "min" | "max" | "atan2" | "pow" => 2,
            _ => {
                return Err(PluginError::InvalidDslPackage(format!(
                    "invalid @require expression `{expr}`: unknown function `{name}`"
                )));
            }
        };
        let mut cursor = look + 1;
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        let arg_count = if cursor < bytes.len() && bytes[cursor] == b')' {
            0usize
        } else {
            let mut count = 1usize;
            let mut depth = 0usize;
            while cursor < bytes.len() {
                match bytes[cursor] {
                    b'(' => depth += 1,
                    b')' => {
                        if depth == 0 {
                            break;
                        }
                        depth -= 1;
                    }
                    b',' if depth == 0 => count += 1,
                    _ => {}
                }
                cursor += 1;
            }
            count
        };
        if arg_count != expected {
            return Err(PluginError::InvalidDslPackage(format!(
                "invalid @require expression `{expr}`: function `{name}` expects {expected} argument(s), found {arg_count}"
            )));
        }
        i = look + 1;
    }
    Ok(())
}

fn build_constraint_vars(
    schema: &PackageSchema,
    params: &BTreeMap<String, Value>,
) -> (BTreeMap<String, f64>, BTreeMap<String, bool>) {
    let mut vars: BTreeMap<String, f64> = BTreeMap::new();
    let mut bools: BTreeMap<String, bool> = BTreeMap::new();
    for spec in &schema.params {
        let val = params.get(&spec.id).unwrap_or(&spec.default);
        match spec.kind {
            PackageParamKind::Length | PackageParamKind::Angle => {
                if let Some(v) = val.as_f64().filter(|v| v.is_finite()) {
                    vars.insert(spec.id.clone(), v);
                }
            }
            PackageParamKind::Count => {
                if let Some(n) = val.as_i64() {
                    vars.insert(spec.id.clone(), n as f64);
                }
            }
            PackageParamKind::Bool => {
                if let Some(flag) = val.as_bool() {
                    bools.insert(spec.id.clone(), flag);
                    vars.insert(spec.id.clone(), if flag { 1.0 } else { 0.0 });
                }
            }
        }
    }
    (vars, bools)
}

fn enforce_constraints(
    schema: &PackageSchema,
    constraints: &[DslConstraint],
    params: &BTreeMap<String, Value>,
) -> Result<(), PluginError> {
    if constraints.is_empty() {
        return Ok(());
    }
    let (vars, bools) = build_constraint_vars(schema, params);

    const EPS: f64 = 1e-9;
    for c in constraints {
        if let Some((guard_id, expected)) = &c.guard
            && bools.get(guard_id.as_str()).copied() != Some(*expected)
        {
            continue;
        }
        let lhs = evaluate_expression(&c.lhs, &vars).map_err(|err| {
            PluginError::DslEvaluation(format!("failed evaluating @require `{}`: {err}", c.lhs))
        })?;
        let rhs = evaluate_expression(&c.rhs, &vars).map_err(|err| {
            PluginError::DslEvaluation(format!("failed evaluating @require `{}`: {err}", c.rhs))
        })?;
        let ok = match c.op {
            CompareOp::Ge => lhs + EPS >= rhs,
            CompareOp::Le => lhs <= rhs + EPS,
            CompareOp::Gt => lhs > rhs + EPS,
            CompareOp::Lt => lhs + EPS < rhs,
            CompareOp::Eq => (lhs - rhs).abs() <= EPS,
            CompareOp::Ne => (lhs - rhs).abs() > EPS,
        };
        if !ok {
            return Err(PluginError::PluginRefused(c.message.clone()));
        }
    }
    Ok(())
}

fn parse_param_line(line: &str, line_no: usize) -> Result<PackageParamSchema, PluginError> {
    let parts: Vec<&str> = line.split('|').map(str::trim).collect();
    if parts.len() < 4 {
        return Err(PluginError::InvalidDslPackage(format!(
            "line {line_no}: @param requires `id | label | kind | default=...` separated by `|`"
        )));
    }
    let id = parts[0].to_owned();
    let label = parts[1].to_owned();
    let kind = match parts[2] {
        "length" => PackageParamKind::Length,
        "angle" => PackageParamKind::Angle,
        "count" | "integer" => PackageParamKind::Count,
        "bool" => PackageParamKind::Bool,
        other => {
            return Err(PluginError::InvalidDslPackage(format!(
                "line {line_no}: unsupported @param kind `{other}` (expected length, angle, count, or bool)"
            )));
        }
    };

    let mut min = None;
    let mut max = None;
    let mut default = None;
    let mut unit = None;
    let mut description = None;

    for token in &parts[3..] {
        if token.is_empty() {
            continue;
        }
        if let Some((k, v)) = token.split_once('=')
            && !k.trim().contains(char::is_whitespace)
        {
            let k = k.trim();
            let v = v.trim();
            match k {
                "min" => {
                    let parsed = v.parse::<f64>().map_err(|_| {
                        PluginError::InvalidDslPackage(format!(
                            "line {line_no}: invalid min `{v}` for `{id}`"
                        ))
                    })?;
                    min = Some(parsed);
                }
                "max" => {
                    let parsed = v.parse::<f64>().map_err(|_| {
                        PluginError::InvalidDslPackage(format!(
                            "line {line_no}: invalid max `{v}` for `{id}`"
                        ))
                    })?;
                    max = Some(parsed);
                }
                "default" => {
                    default = Some(parse_param_default(kind, v, &id, line_no)?);
                }
                "unit" => {
                    unit = Some(v.to_owned());
                }
                "description" => {
                    description = Some(v.to_owned());
                }
                other => {
                    return Err(PluginError::InvalidDslPackage(format!(
                        "line {line_no}: unknown @param attribute `{other}`"
                    )));
                }
            }
        } else if description.is_none() {
            description = Some((*token).to_owned());
        } else {
            return Err(PluginError::InvalidDslPackage(format!(
                "line {line_no}: unexpected @param trailing segment `{token}`"
            )));
        }
    }

    let default = default.ok_or_else(|| {
        PluginError::InvalidDslPackage(format!(
            "line {line_no}: @param `{id}` is missing `default=...`"
        ))
    })?;

    Ok(PackageParamSchema {
        id,
        label,
        kind,
        min,
        max,
        default,
        unit,
        description,
    })
}

fn parse_param_default(
    kind: PackageParamKind,
    raw: &str,
    id: &str,
    line_no: usize,
) -> Result<Value, PluginError> {
    match kind {
        PackageParamKind::Length | PackageParamKind::Angle => {
            let v = raw.parse::<f64>().map_err(|_| {
                PluginError::InvalidDslPackage(format!(
                    "line {line_no}: default `{raw}` for `{id}` must be a finite number"
                ))
            })?;
            if !v.is_finite() {
                return Err(PluginError::InvalidDslPackage(format!(
                    "line {line_no}: default for `{id}` must be finite"
                )));
            }
            Ok(json!(v))
        }
        PackageParamKind::Count => {
            let v = raw.parse::<i64>().map_err(|_| {
                PluginError::InvalidDslPackage(format!(
                    "line {line_no}: default `{raw}` for `{id}` must be an integer"
                ))
            })?;
            Ok(json!(v))
        }
        PackageParamKind::Bool => match raw {
            "true" => Ok(json!(true)),
            "false" => Ok(json!(false)),
            _ => Err(PluginError::InvalidDslPackage(format!(
                "line {line_no}: default `{raw}` for `{id}` must be `true` or `false`"
            ))),
        },
    }
}

enum ParamReplacement {
    Float(f64),
    Int(i64),
    Bool(bool),
}

fn format_dsl_f64(value: f64) -> String {
    let rendered = format!("{value}");
    if rendered.contains('.') || rendered.contains('e') || rendered.contains('E') {
        rendered
    } else {
        format!("{rendered}.0")
    }
}

/// Rewrite all declared numeric, count, and bool `const` parameter declarations in a single
/// linear scan (`O(L)`) over the `.rs` source string instead of `O(P * L)` full-string clones.
fn specialize_dsl_source(
    source: &str,
    schema: &PackageSchema,
    params: &BTreeMap<String, Value>,
) -> Result<String, PluginError> {
    if schema.params.is_empty() {
        return Ok(source.to_owned());
    }

    let mut targets: BTreeMap<&str, ParamReplacement> = BTreeMap::new();
    for spec in &schema.params {
        let val = params.get(&spec.id).unwrap_or(&spec.default);
        let replacement = match spec.kind {
            PackageParamKind::Length | PackageParamKind::Angle => {
                let num = val.as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
                    PluginError::DslEvaluation(format!("parameter `{}` must be finite", spec.id))
                })?;
                ParamReplacement::Float(num)
            }
            PackageParamKind::Count => {
                let n = val.as_i64().ok_or_else(|| {
                    PluginError::DslEvaluation(format!(
                        "count parameter `{}` must be an integer",
                        spec.id
                    ))
                })?;
                ParamReplacement::Int(n)
            }
            PackageParamKind::Bool => {
                let flag = val.as_bool().ok_or_else(|| {
                    PluginError::DslEvaluation(format!(
                        "bool parameter `{}` must be a boolean",
                        spec.id
                    ))
                })?;
                ParamReplacement::Bool(flag)
            }
        };
        targets.insert(spec.id.as_str(), replacement);
    }

    let mut out = String::with_capacity(source.len() + 64);
    let mut replaced: BTreeSet<&str> = BTreeSet::new();

    for (line_idx, line) in source.lines().enumerate() {
        if line_idx > 0 {
            out.push('\n');
        }
        if let Some((name, rewritten)) = try_rewrite_const_line(line, &targets, &replaced) {
            out.push_str(&rewritten);
            replaced.insert(name);
        } else {
            out.push_str(line);
        }
    }
    if source.ends_with('\n') {
        out.push('\n');
    }

    // Fallback to `cadio_design::rewrite_param_literal` for any non-standard multi-line numeric
    // declaration not matched by the fast single-line pass, and fail cleanly on missing bools.
    let mut current = out;
    for spec in &schema.params {
        if replaced.contains(spec.id.as_str()) {
            continue;
        }
        match targets.get(spec.id.as_str()) {
            Some(ParamReplacement::Float(num)) => {
                current = cadio_design::rewrite_param_literal(&current, &spec.id, *num)
                    .map_err(|err| PluginError::DslEvaluation(err.to_string()))?;
            }
            Some(ParamReplacement::Int(n)) => {
                current = cadio_design::rewrite_param_literal(&current, &spec.id, *n as f64)
                    .map_err(|err| PluginError::DslEvaluation(err.to_string()))?;
            }
            Some(ParamReplacement::Bool(_)) => {
                return Err(PluginError::InvalidDslPackage(format!(
                    "declared bool parameter `{}` has no matching `const {}: bool = ...;` in .rs source",
                    spec.id, spec.id
                )));
            }
            None => {}
        }
    }
    Ok(current)
}

fn coerce_schema_overrides(
    schema: &PackageSchema,
    raw: &Value,
    reject_unknown: bool,
) -> Result<Value, PluginError> {
    if raw.is_null() {
        return Ok(Value::Object(serde_json::Map::new()));
    }
    let Some(obj) = raw.as_object() else {
        return Err(PluginError::InvalidSchema(
            "custom feature parameters must be a JSON object".to_owned(),
        ));
    };
    let mut out = serde_json::Map::with_capacity(obj.len());
    for (k, v) in obj {
        let Some(spec) = schema.params.iter().find(|p| p.id == *k) else {
            if reject_unknown {
                return Err(PluginError::InvalidSchema(format!(
                    "unknown parameter `{k}` for `{}`",
                    schema.type_id
                )));
            }
            out.insert(k.clone(), v.clone());
            continue;
        };
        if spec.kind == PackageParamKind::Count
            && v.as_i64().is_none()
            && let Some(num) = v.as_f64()
            && num.is_finite()
            && num.fract() == 0.0
            && num >= (i64::MIN as f64)
            && num <= (i64::MAX as f64)
        {
            out.insert(k.clone(), Value::from(num as i64));
            continue;
        }
        out.insert(k.clone(), v.clone());
    }
    Ok(Value::Object(out))
}

fn extract_current_const_values(
    source: &str,
    schema: &PackageSchema,
) -> serde_json::Map<String, Value> {
    let specs: BTreeMap<&str, &PackageParamSchema> = schema
        .params
        .iter()
        .map(|spec| (spec.id.as_str(), spec))
        .collect();
    let mut out = serde_json::Map::with_capacity(schema.params.len());
    for line in source.lines() {
        let code_raw = line.split_once("//").map_or(line, |(head, _)| head);
        let trimmed = code_raw.trim();
        let rest = trimmed
            .strip_prefix("pub ")
            .map_or(trimmed, str::trim_start);
        let Some(after_const) = rest.strip_prefix("const ") else {
            continue;
        };
        let after_const = after_const.trim_start();
        let name_len = after_const
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        if name_len == 0 {
            continue;
        }
        let name = &after_const[..name_len];
        let Some(&spec) = specs.get(name) else {
            continue;
        };
        if out.contains_key(name) {
            continue;
        }
        let Some(after_colon) = after_const[name_len..].trim_start().strip_prefix(':') else {
            continue;
        };
        let Some((_, rhs_part)) = after_colon.split_once('=') else {
            continue;
        };
        let rhs_trimmed = rhs_part.trim();
        let Some(rhs_expr) = rhs_trimmed.strip_suffix(';') else {
            continue;
        };
        let rhs_expr = rhs_expr.trim();
        let parsed = match spec.kind {
            PackageParamKind::Bool => match rhs_expr {
                "true" => Some(Value::Bool(true)),
                "false" => Some(Value::Bool(false)),
                _ => None,
            },
            PackageParamKind::Count => {
                let cleaned = rhs_expr.replace('_', "");
                let stripped = [
                    "i64", "i32", "i16", "i8", "u64", "u32", "u16", "u8", "usize", "isize",
                ]
                .iter()
                .find_map(|sfx| cleaned.strip_suffix(sfx))
                .unwrap_or(&cleaned);
                stripped.parse::<i64>().ok().map(Value::from)
            }
            PackageParamKind::Length | PackageParamKind::Angle => {
                let inner = rhs_expr
                    .strip_suffix(".mm()")
                    .or_else(|| rhs_expr.strip_suffix(".deg()"))
                    .or_else(|| {
                        rhs_expr
                            .strip_prefix("mm(")
                            .and_then(|s| s.strip_suffix(')'))
                    })
                    .or_else(|| {
                        rhs_expr
                            .strip_prefix("deg(")
                            .and_then(|s| s.strip_suffix(')'))
                    })
                    .unwrap_or(rhs_expr)
                    .trim();
                let cleaned = inner.replace('_', "");
                let stripped = cleaned
                    .strip_suffix("f64")
                    .or_else(|| cleaned.strip_suffix("f32"))
                    .unwrap_or(&cleaned);
                stripped
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(|v| json!(v))
            }
        };
        if let Some(val) = parsed {
            out.insert(spec.id.clone(), val);
        }
    }
    for spec in &schema.params {
        out.entry(spec.id.clone())
            .or_insert_with(|| spec.default.clone());
    }
    out
}

fn try_rewrite_const_line<'a>(
    line: &str,
    targets: &BTreeMap<&'a str, ParamReplacement>,
    replaced: &BTreeSet<&str>,
) -> Option<(&'a str, String)> {
    let (code_raw, trailing_comment) = match line.split_once("//") {
        Some((head, tail)) => (head, Some(tail)),
        None => (line, None),
    };
    let code = code_raw.trim();
    let (vis, after_vis) = match code.strip_prefix("pub ") {
        Some(rest) => ("pub ", rest.trim_start()),
        None => ("", code),
    };
    let after_const = after_vis.strip_prefix("const ")?.trim_start();
    let name_len = after_const
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    if name_len == 0 {
        return None;
    }
    let name = &after_const[..name_len];
    let (&key, replacement) = targets.get_key_value(name)?;
    if replaced.contains(key) {
        return None;
    }
    let after_name = after_const[name_len..].trim_start();
    let after_colon = after_name.strip_prefix(':')?.trim_start();
    let (ty_part, rhs_part) = after_colon.split_once('=')?;
    let ty_trimmed = ty_part.trim();
    let rhs_trimmed = rhs_part.trim();
    if !rhs_trimmed.ends_with(';') {
        return None;
    }
    let rhs_expr = rhs_trimmed.trim_end_matches(';').trim();
    let indent_len = line.len() - line.trim_start().len();
    let indent = &line[..indent_len];

    let new_rhs = match replacement {
        ParamReplacement::Bool(flag) => {
            if ty_trimmed != "bool" {
                return None;
            }
            if *flag {
                "true".to_owned()
            } else {
                "false".to_owned()
            }
        }
        ParamReplacement::Int(n) => {
            if !matches!(ty_trimmed, "i64" | "i32" | "usize" | "u64" | "u32") {
                return None;
            }
            format!("{n}")
        }
        ParamReplacement::Float(val) => {
            if ty_trimmed == "f64" || ty_trimmed == "f32" {
                format_dsl_f64(*val)
            } else if rhs_expr.ends_with(".mm()") {
                format!("{}.mm()", format_dsl_f64(*val))
            } else if rhs_expr.ends_with(".deg()") {
                format!("{}.deg()", format_dsl_f64(*val))
            } else if rhs_expr.starts_with("mm(") && rhs_expr.ends_with(')') {
                format!("mm({})", format_dsl_f64(*val))
            } else {
                return None;
            }
        }
    };

    let mut rewritten = format!("{indent}{vis}const {key}: {ty_trimmed} = {new_rhs};");
    if let Some(comment) = trailing_comment {
        rewritten.push_str(" //");
        rewritten.push_str(comment);
    }
    Some((key, rewritten))
}

fn rewrite_ids_in_value(value: &mut Value, id_map: &BTreeMap<String, String>) {
    match value {
        Value::String(s) => {
            if let Some(mapped) = id_map.get(s.as_str()) {
                *s = mapped.clone();
            }
        }
        Value::Array(items) => {
            for item in items {
                rewrite_ids_in_value(item, id_map);
            }
        }
        Value::Object(map) => {
            for val in map.values_mut() {
                rewrite_ids_in_value(val, id_map);
            }
        }
        _ => {}
    }
}

fn title_case_param(name: &str) -> String {
    name.split('_')
        .filter(|seg| !seg.is_empty())
        .map(|seg| {
            let mut chars = seg.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

/// Normalize and validate a 64-character hexadecimal SHA-256 digest pin.
pub fn normalize_sha256_pin(raw: &str) -> Result<String, PluginError> {
    let trimmed = raw
        .trim()
        .strip_prefix("sha256:")
        .or_else(|| raw.trim().strip_prefix("SHA256:"))
        .unwrap_or_else(|| raw.trim());
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(PluginError::InvalidDigest(format!(
            "expected a 64-character hex SHA-256 digest (optional `sha256:` prefix), got `{}`",
            raw.trim()
        )));
    }
    Ok(trimmed.to_ascii_lowercase())
}

/// Verify `bytes` against a mandatory SHA-256 hex digest pin and return the normalized digest.
pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> Result<String, PluginError> {
    let expected = normalize_sha256_pin(expected_hex)?;
    let actual = sha256_hex(bytes);
    if actual != expected {
        return Err(PluginError::DigestMismatch { expected, actual });
    }
    Ok(actual)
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
            reason: "only `cadio_design::*` and `std::f64::consts::*` imports are permitted in .rs packages".to_owned(),
        });
    }
    Ok(())
}

/// Replace Rust comments (`//`, `/* ... */` nested) and string/char literals with ASCII spaces
/// while preserving code tokens and offsets.
fn strip_rust_comments_and_literals(source: &str) -> String {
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
