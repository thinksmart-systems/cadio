//! Resolve a feature edit once for inspector, pointer preview and release.
//! The resulting command still goes through normal policy and document replay.
use crate::session::{Session, params::ParamRow};
use serde_json::{Value, json};

pub(crate) fn resolve_handle(
    doc: &Session,
    handle: &crate::manipulator::GizmoHandle,
    value: f32,
) -> Result<(&'static str, Value), String> {
    // Context handles append a new operation to the selected faces or edges.
    // A prior operation on the same body can own an unrelated field of the same name.
    if handle.is_context_preview {
        if !value.is_finite() {
            return Err("Enter a finite number".into());
        }
        return Ok((handle.row.command, handle.row.parameters(value)));
    }
    resolve(doc, &handle.row, value)
}

pub(crate) fn resolve(
    doc: &Session,
    row: &ParamRow,
    value: f32,
) -> Result<(&'static str, Value), String> {
    if !value.is_finite() {
        return Err("Enter a finite number".into());
    }
    let direct = || Ok((row.command, row.parameters(value)));
    let Some(id) = row.base["id"].as_str() else {
        return direct();
    };
    if let Some(source) = doc.authored_rust_source()
        && let Some((_, owner)) = doc.ast_ownership_for_feature_param(id, &row.key)
    {
        let next = cadio_design::rewrite_ast_binding(source, owner, f64::from(value))
            .map_err(|e| e.to_string())?;
        return Ok(("doc.apply_rust_dsl", json!({"source":next})));
    }
    if row.command != "doc.set_params" {
        return direct();
    }
    let Some((target, expr)) = doc.binding_for_feature_param(id, &row.key) else {
        return direct();
    };
    let refused = || format!("{target} is driven by {expr}. Edit its source parameter.");
    // Only identity and division by a positive literal have a single supported inverse.
    let (name, factor) = match expr.split_once('/') {
        Some((name, divisor)) => (
            name.trim(),
            divisor.trim().parse::<f64>().map_err(|_| refused())?,
        ),
        None => (expr.trim(), 1.),
    };
    if !factor.is_finite()
        || factor <= 0.
        || doc.active_configuration().is_some()
        || doc
            .parameters()
            .get(name)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .is_none()
        || doc
            .evaluated_bindings()
            .get(target)
            .is_none_or(|v| *v as f32 != row.value)
    {
        return Err(refused());
    }
    // Preserve the decimal a person typed rather than widening an f32 approximation.
    let next = value.to_string().parse::<f64>().map_err(|_| refused())? * factor;
    if !next.is_finite() {
        return Err(refused());
    }
    Ok((
        "doc.set_parameter",
        json!({"name":name,"expr":next.to_string()}),
    ))
}
