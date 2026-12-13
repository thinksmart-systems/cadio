//! Resolve selected inputs without replacing the declarations in a project.
use super::*;

pub(super) fn validate(overrides: &BTreeMap<String, f64>) -> Result<(), DslEvalError> {
    for (key, value) in overrides {
        if !cadio_model::is_valid_identifier(key) {
            return Err(DslEvalError::new(
                1,
                1,
                format!("override `{key}` is not a valid parameter identifier"),
            ));
        }
        if !value.is_finite() {
            return Err(DslEvalError::new(
                1,
                1,
                format!("override `{key}` must be a finite number, got {value}"),
            ));
        }
    }

    Ok(())
}

pub(super) fn resolve(
    parts: Vec<TrackedPart>,
    overrides: &BTreeMap<String, f64>,
    mut matched: BTreeSet<String>,
    document: &mut Document,
) -> Result<Vec<Part>, DslEvalError> {
    // Capture the authored parameters in the document before materializing
    // concrete inputs for the parts used by rule checks.
    let mut resolved = Vec::with_capacity(parts.len());
    for tp in parts {
        let mut part = tp.part;
        for (name, value) in overrides {
            if part.parameters().contains_key(name) {
                matched.insert(name.clone());
                part = part.param(name, fmt_rust_float(clean_zero(*value)));
            }
        }
        resolved.push(part);
    }
    for (name, value) in overrides {
        if !matched.contains(name) {
            return Err(DslEvalError::new(
                1,
                1,
                format!(
                    "unknown configuration override `{name}`: no matching `const`, `let`, or `Part::param` binding found"
                ),
            ));
        }
        // Only a standalone result lacks a configuration row for resolve_bindings.
        if document.active_configuration.is_none()
            && let Some(expr) = document.parameters.get_mut(name)
        {
            *expr = fmt_rust_float(clean_zero(*value));
        }
    }
    Ok(resolved)
}
