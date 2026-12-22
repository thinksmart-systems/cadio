//! A modeling refusal can locate its subject or retry a valid reduced dimension.
use crate::session::{Registry, Session};
use serde_json::Value;

pub(crate) fn extract_entity_params(params: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |id: &str| {
        let trimmed = id.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_owned());
        }
    };
    for key in [
        "id",
        "a",
        "b",
        "target",
        "tool",
        "on",
        "entity",
        "definition",
    ] {
        if let Some(value) = params.get(key).and_then(Value::as_str) {
            push_unique(value);
        }
    }
    if let Some(ids) = params.get("ids").and_then(Value::as_array) {
        for item in ids {
            if let Some(value) = item.as_str() {
                push_unique(value);
            }
        }
    }
    out
}
const REFUSAL_NUMERIC_KEYS: &[&str] = &[
    "radius", "wall", "value", "distance", "width", "height", "length", "depth", "above", "below",
    "reach",
];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RefusalCard {
    pub command: String,
    pub params: Value,
    pub reason: String,
    pub targets: Vec<String>,
    pub numeric_param: Option<(String, f64, Option<f64>)>,
    pub exclusive_min: Option<f64>,
}

impl RefusalCard {
    pub fn can_reduce_50(&self) -> bool {
        let Some((_, value, schema_min)) = &self.numeric_param else {
            return false;
        };
        let halved = *value * 0.5;
        if !halved.is_finite() || halved <= 0.0 {
            return false;
        }
        if let Some(emin) = self.exclusive_min
            && halved <= emin
        {
            return false;
        }
        schema_min.is_none_or(|min| halved >= min)
    }

    pub fn locate_target(&self, session: &Session) -> Option<String> {
        self.targets.iter().find_map(|target| {
            session
                .features()
                .iter()
                .find(|feature| {
                    !feature.suppressed
                        && !feature.hidden
                        && feature.geometry
                        && feature.id == *target
                })
                .map(|feature| feature.id.clone())
        })
    }

    /// Structured recovery hints matching the GUI refusal card (`targets`, `locate`, `reduce_50`).
    /// Returns `None` when no actionable recovery hint exists.
    pub(crate) fn remediation_json(&self, session: &Session) -> Option<Value> {
        let mut obj = serde_json::Map::new();
        if !self.targets.is_empty() {
            obj.insert("targets".to_owned(), serde_json::json!(self.targets));
        }
        if let Some(target) = self.locate_target(session) {
            obj.insert("locate".to_owned(), serde_json::json!(target));
        }
        if self.can_reduce_50()
            && let Some((param, value, _)) = &self.numeric_param
        {
            obj.insert(
                "reduce_50".to_owned(),
                serde_json::json!({
                    "param": param,
                    "current_value": value,
                    "suggested_value": *value * 0.5,
                }),
            );
        }
        (!obj.is_empty()).then_some(Value::Object(obj))
    }
}

fn schema_has_number(property: &Value) -> bool {
    match property.get("type") {
        Some(Value::String(kind)) => kind == "number",
        Some(Value::Array(items)) => items.iter().any(|item| item.as_str() == Some("number")),
        _ => false,
    }
}

type ExtractedNumericParam = (Option<(String, f64, Option<f64>)>, Option<f64>);

fn extract_numeric_param(
    registry: &crate::session::Registry,
    command: &str,
    params: &Value,
) -> ExtractedNumericParam {
    let Some(cmd) = registry.get(command) else {
        return (None, None);
    };
    let schema = cmd.params_schema();
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return (None, None);
    };
    for &key in REFUSAL_NUMERIC_KEYS {
        let Some(prop) = properties.get(key) else {
            continue;
        };
        if !schema_has_number(prop) {
            continue;
        }
        let Some(value) = params.get(key).and_then(Value::as_f64) else {
            continue;
        };
        if !value.is_finite() || value <= 0.0 {
            continue;
        }
        let min = prop.get("minimum").and_then(Value::as_f64);
        let emin = prop.get("exclusiveMinimum").and_then(Value::as_f64);
        let schema_min = emin.or(min);
        return (Some((key.to_owned(), value, schema_min)), emin);
    }
    (None, None)
}

fn is_entity_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '/' | '-')
}

pub(crate) fn contains_entity_token(haystack: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let mut offset = 0;
    while let Some(pos) = haystack[offset..].find(token) {
        let start = offset + pos;
        let end = start + token.len();
        let before_ok = haystack[..start]
            .chars()
            .next_back()
            .is_none_or(|ch| !is_entity_ident_char(ch));
        let after_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|ch| !is_entity_ident_char(ch));
        if before_ok && after_ok {
            return true;
        }
        offset = start + token.chars().next().map_or(1, char::len_utf8);
    }
    false
}

impl RefusalCard {
    pub(crate) fn from_command(
        registry: &Registry,
        session: &Session,
        command: &str,
        params: &Value,
        reason: &str,
    ) -> Self {
        let mut targets = extract_entity_params(params);
        let drawn: Vec<String> = session
            .scene()
            .into_iter()
            .filter(crate::gpu::drawn)
            .map(|entity| entity.id.to_string())
            .collect();
        for id in &drawn {
            if contains_entity_token(reason, id) && !targets.iter().any(|existing| existing == id) {
                targets.push(id.clone());
            }
        }
        let (numeric_param, exclusive_min) = extract_numeric_param(registry, command, params);
        RefusalCard {
            command: command.to_owned(),
            params: params.clone(),
            reason: reason.to_owned(),
            targets,
            numeric_param,
            exclusive_min,
        }
    }

    /// Plain-language recovery guidance stating what parameter or selection to adjust
    /// alongside the kernel's exact refusal reason (Kubai 022).
    pub(crate) fn recovery_hint(&self) -> String {
        let lower = self.reason.to_ascii_lowercase();
        if let Some((key, value, schema_min)) = &self.numeric_param {
            if self.can_reduce_50() {
                let halved = *value * 0.5;
                return format!(
                    "Try reducing `{key}` (currently {value:.2}) or use Halve dimension ({halved:.2})."
                );
            }
            if let Some(min) = schema_min {
                return format!(
                    "Adjust `{key}` (currently {value:.2}, minimum {min:.2}) in Edit parameters."
                );
            }
            return format!("Adjust `{key}` (currently {value:.2}) in Edit parameters.");
        }
        if lower.contains("self-intersect")
            || lower.contains("open")
            || lower.contains("closed")
            || lower.contains("loop")
            || lower.contains("profile")
        {
            return "Close the profile without crossing segments, then retry.".to_owned();
        }
        if lower.contains("parallel")
            || lower.contains("coplanar")
            || lower.contains("axis")
            || lower.contains("plane")
            || lower.contains("edge")
            || lower.contains("face")
            || lower.contains("target")
            || lower.contains("entity")
            || lower.contains("select")
        {
            return if self.targets.is_empty() {
                "Select a valid target face, edge, or reference plane and retry.".to_owned()
            } else {
                "Inspect the referenced geometry with Locate or choose a different target."
                    .to_owned()
            };
        }
        if lower.contains("disjoint")
            || lower.contains("overlap")
            || lower.contains("intersect")
            || lower.contains("boolean")
        {
            return "Reposition the bodies so they overlap cleanly, then retry.".to_owned();
        }
        "Adjust the operation parameters in Edit parameters and retry.".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn recovery_hint_names_numeric_param_and_halved_value() {
        let card = RefusalCard {
            command: "doc.fillet".into(),
            params: json!({"id": "b1", "radius": 8.0}),
            reason: "fillet radius exceeds adjacent edge length".into(),
            targets: vec!["b1".into()],
            numeric_param: Some(("radius".into(), 8.0, Some(0.1))),
            exclusive_min: Some(0.0),
        };
        let hint = card.recovery_hint();
        assert!(hint.contains("radius"));
        assert!(hint.contains("8.00"));
        assert!(hint.contains("4.00"));
    }

    #[test]
    fn recovery_hint_respects_schema_minimum_when_halving_unavailable() {
        let card = RefusalCard {
            command: "doc.shell".into(),
            params: json!({"id": "b1", "wall": 0.6}),
            reason: "wall thickness too small".into(),
            targets: vec!["b1".into()],
            numeric_param: Some(("wall".into(), 0.6, Some(0.5))),
            exclusive_min: None,
        };
        assert!(!card.can_reduce_50());
        let hint = card.recovery_hint();
        assert!(hint.contains("wall"));
        assert!(hint.contains("minimum 0.50"));
    }

    #[test]
    fn recovery_hint_guides_profile_and_selection_refusals() {
        let profile = RefusalCard {
            command: "doc.extrude".into(),
            params: json!({}),
            reason: "profile loop is self-intersecting".into(),
            targets: vec![],
            numeric_param: None,
            exclusive_min: None,
        };
        assert!(profile.recovery_hint().contains("Close the profile"));

        let parallel = RefusalCard {
            command: "doc.mate".into(),
            params: json!({}),
            reason: "planes are parallel".into(),
            targets: vec!["b1".into()],
            numeric_param: None,
            exclusive_min: None,
        };
        assert!(parallel.recovery_hint().contains("Locate"));
    }
}
