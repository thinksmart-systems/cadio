//! Custom feature schema and persisted instance contracts.
//!
//! A custom feature declares a typed parameter and topology-selector schema
//! ([`CustomFeatureSchema`]) and lowers into ordinary [`crate::Record`] entries in
//! [`crate::Document::program`]. Persisting a [`CustomFeatureInstance`] alongside those
//! lowered records keeps documents portable when the authoring plugin is absent while
//! enabling composite feature-tree folding and parameter re-evaluation when it is present.

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The kind of parameter accepted by a custom feature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CustomFeatureParamKind {
    /// Length expressed in the document's declared unit (typically mm).
    Length,
    /// Angle in degrees.
    Angle,
    /// Dimensionless floating-point number.
    Number,
    /// Signed 64-bit integer count or index.
    Integer,
    /// Boolean toggle.
    Bool,
    /// Closed set of named choices.
    Enum { options: Vec<String> },
    /// Free-form text value.
    String,
    /// Semantic face selector expression or face reference.
    FaceSelector,
    /// Semantic edge selector expression or edge reference.
    EdgeSelector,
    /// Target body/feature identifier in the active document.
    BodyRef,
}

/// One typed parameter or input slot declared by a custom feature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CustomFeatureParam {
    pub name: String,
    pub label: String,
    pub kind: CustomFeatureParamKind,
    pub default: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Metadata and parameter schema describing a reusable custom feature type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CustomFeatureSchema {
    /// Namespaced feature type identifier, e.g. `cadio.std/counterbore_hole`.
    pub type_id: String,
    /// Semantic version string, e.g. `1.0.0`.
    pub version: String,
    /// Human-readable display label shown in the toolbar, feature tree, and inspector.
    pub display_name: String,
    /// Grouping category (e.g. `holes`, `fasteners`, `enclosure`).
    pub category: String,
    /// Short one-line description of what this custom feature creates.
    pub summary: String,
    /// Ordered parameter and input-slot descriptors.
    pub params: Vec<CustomFeatureParam>,
}

/// Why supplied custom feature parameters failed schema validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomFeatureParamError {
    pub param: String,
    pub reason: String,
}

impl CustomFeatureParamError {
    pub fn new(param: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            param: param.into(),
            reason: reason.into(),
        }
    }
}

impl fmt::Display for CustomFeatureParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.param.is_empty() {
            f.write_str(&self.reason)
        } else {
            write!(f, "parameter `{}`: {}", self.param, self.reason)
        }
    }
}

impl std::error::Error for CustomFeatureParamError {}

impl CustomFeatureSchema {
    /// Validate a JSON object of supplied parameters against this schema, filling in
    /// declared defaults for omitted fields and rejecting unknown or out-of-range values.
    pub fn validate_params(
        &self,
        supplied: &Value,
    ) -> Result<BTreeMap<String, Value>, CustomFeatureParamError> {
        let map = match supplied {
            Value::Object(map) => map,
            Value::Null => {
                return self.validate_params(&Value::Object(serde_json::Map::new()));
            }
            _ => {
                return Err(CustomFeatureParamError::new(
                    "",
                    "custom feature parameters must be a JSON object",
                ));
            }
        };

        for key in map.keys() {
            if !self.params.iter().any(|p| p.name == *key) {
                return Err(CustomFeatureParamError::new(
                    key,
                    format!("unknown parameter for `{}`", self.type_id),
                ));
            }
        }

        let mut resolved = BTreeMap::new();
        for spec in &self.params {
            let value = map
                .get(&spec.name)
                .filter(|v| !v.is_null())
                .unwrap_or(&spec.default);
            validate_param_value(spec, value)?;
            resolved.insert(spec.name.clone(), value.clone());
        }
        Ok(resolved)
    }
}

fn validate_param_value(
    spec: &CustomFeatureParam,
    value: &Value,
) -> Result<(), CustomFeatureParamError> {
    match &spec.kind {
        CustomFeatureParamKind::Length
        | CustomFeatureParamKind::Angle
        | CustomFeatureParamKind::Number => {
            let Some(n) = value.as_f64() else {
                return Err(CustomFeatureParamError::new(
                    &spec.name,
                    "expected a finite number",
                ));
            };
            if !n.is_finite() {
                return Err(CustomFeatureParamError::new(
                    &spec.name,
                    "expected a finite number",
                ));
            }
            if let Some(min) = spec.min
                && n < min
            {
                return Err(CustomFeatureParamError::new(
                    &spec.name,
                    format!("value {n} is below minimum {min}"),
                ));
            }
            if let Some(max) = spec.max
                && n > max
            {
                return Err(CustomFeatureParamError::new(
                    &spec.name,
                    format!("value {n} exceeds maximum {max}"),
                ));
            }
        }
        CustomFeatureParamKind::Integer => {
            let Some(n) = value.as_i64() else {
                return Err(CustomFeatureParamError::new(
                    &spec.name,
                    "expected an integer",
                ));
            };
            if let Some(min) = spec.min
                && (n as f64) < min
            {
                return Err(CustomFeatureParamError::new(
                    &spec.name,
                    format!("value {n} is below minimum {min}"),
                ));
            }
            if let Some(max) = spec.max
                && (n as f64) > max
            {
                return Err(CustomFeatureParamError::new(
                    &spec.name,
                    format!("value {n} exceeds maximum {max}"),
                ));
            }
        }
        CustomFeatureParamKind::Bool => {
            if !value.is_boolean() {
                return Err(CustomFeatureParamError::new(
                    &spec.name,
                    "expected a boolean",
                ));
            }
        }
        CustomFeatureParamKind::Enum { options } => {
            let Some(choice) = value.as_str() else {
                return Err(CustomFeatureParamError::new(
                    &spec.name,
                    "expected a string option",
                ));
            };
            if !options.iter().any(|opt| opt == choice) {
                return Err(CustomFeatureParamError::new(
                    &spec.name,
                    format!("unsupported option `{choice}`"),
                ));
            }
        }
        CustomFeatureParamKind::String
        | CustomFeatureParamKind::FaceSelector
        | CustomFeatureParamKind::EdgeSelector
        | CustomFeatureParamKind::BodyRef => {
            if !value.is_string() {
                return Err(CustomFeatureParamError::new(
                    &spec.name,
                    "expected a string",
                ));
            }
        }
    }
    Ok(())
}

/// A persisted instance of a custom feature inside a [`crate::Document`].
///
/// The instance records the authored parameters and the ordered ids of the lowered
/// [`crate::Record`] entries it produced in `Document::program`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CustomFeatureInstance {
    /// Stable instance identity within the document (e.g. `cbore_1`).
    pub id: String,
    /// Namespaced custom feature type id (e.g. `cadio.std/counterbore_hole`).
    pub type_id: String,
    /// Version of the custom feature that produced `member_records`.
    pub version: String,
    /// Human-readable label shown in the feature tree.
    pub display_name: String,
    /// Validated authored parameter map stored in canonical sorted order.
    pub params: BTreeMap<String, Value>,
    /// Ordered ids of lowered program records owned by this custom feature instance.
    pub member_records: Vec<String>,
    /// Whether the entire custom feature instance is suppressed.
    #[serde(default)]
    pub suppressed: bool,
}

/// Validate a custom feature instance id (non-empty `/`-separated segments of ASCII
/// alphanumeric, `.`, `-`, `_`).
pub fn is_valid_custom_feature_id(id: &str) -> bool {
    !id.is_empty()
        && !id.split('/').any(|seg| seg.is_empty())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '/'))
}

/// Validate a namespaced custom feature type id (non-empty ASCII alphanumeric, `.`, `-`, `_`, `/`).
pub fn is_valid_custom_feature_type_id(type_id: &str) -> bool {
    !type_id.is_empty()
        && type_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '/'))
}
