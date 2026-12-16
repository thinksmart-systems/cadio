//! Reusable, schema-driven custom features that lower to standard `cadio-model` records.
//!
//! Any Rust crate can implement [`CustomFeature`] and distribute it via Cargo. Applying a
//! custom feature validates parameters against [`CustomFeatureSchema`], executes ordinary
//! [`Part`] modeling operations, and records a [`CustomFeatureInstance`] grouping the
//! lowered record ids so the feature tree, inspector, and agent surface can treat them as
//! one parametric engineering intent.

pub mod builtins;

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use cadio_model::{
    CustomFeatureInstance, CustomFeatureParamError, CustomFeatureSchema, is_valid_custom_feature_id,
};
use serde_json::Value;

use crate::part::Part;

/// Why applying a custom feature was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CustomFeatureError {
    InvalidInstanceId(String),
    DuplicateInstanceId(String),
    UnknownType(String),
    InvalidParam(CustomFeatureParamError),
    Geometry(String),
}

impl fmt::Display for CustomFeatureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInstanceId(id) => write!(f, "invalid custom feature id `{id}`"),
            Self::DuplicateInstanceId(id) => {
                write!(f, "custom feature id `{id}` is already used in this part")
            }
            Self::UnknownType(type_id) => write!(f, "unknown custom feature `{type_id}`"),
            Self::InvalidParam(err) => write!(f, "{err}"),
            Self::Geometry(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for CustomFeatureError {}

impl From<CustomFeatureParamError> for CustomFeatureError {
    fn from(value: CustomFeatureParamError) -> Self {
        Self::InvalidParam(value)
    }
}

/// A reusable parametric CAD feature distributed as ordinary Rust code.
///
/// Implementations describe their parameters via [`Self::schema`] and lower into standard
/// [`Part`] features inside [`Self::apply`].
pub trait CustomFeature: Send + Sync {
    /// Parameter, selector-slot, and display metadata for this custom feature.
    fn schema(&self) -> CustomFeatureSchema;

    /// Append this custom feature's lowered modeling operations onto `part`.
    ///
    /// `params` has already been validated and default-filled against [`Self::schema`].
    /// Implementations should prefix generated feature ids with `instance_id` (for example
    /// `format!("{instance_id}__bore")`) so multiple instances in one part never collide.
    fn apply(
        &self,
        instance_id: &str,
        params: &BTreeMap<String, Value>,
        part: Part,
    ) -> Result<Part, CustomFeatureError>;
}

/// Deterministic registry of available [`CustomFeature`] implementations.
#[derive(Default, Clone)]
pub struct CustomFeatureRegistry {
    features: BTreeMap<String, Arc<dyn CustomFeature>>,
}

impl CustomFeatureRegistry {
    /// Empty registry with no custom features registered.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registry pre-populated with Cadio's built-in reference custom features.
    pub fn with_builtins() -> Self {
        let mut reg = Self::new();
        builtins::register_builtins(&mut reg);
        reg
    }

    /// Register a custom feature implementation under its `schema().type_id`.
    pub fn register<F>(&mut self, feature: F) -> &mut Self
    where
        F: CustomFeature + 'static,
    {
        let type_id = feature.schema().type_id;
        self.features.insert(type_id, Arc::new(feature));
        self
    }

    /// Look up a registered custom feature by its namespaced `type_id`.
    pub fn get(&self, type_id: &str) -> Option<&dyn CustomFeature> {
        self.features.get(type_id).map(Arc::as_ref)
    }

    /// All registered custom feature schemas in deterministic `type_id` order.
    pub fn schemas(&self) -> Vec<CustomFeatureSchema> {
        self.features.values().map(|f| f.schema()).collect()
    }

    /// Look up `type_id` and apply it onto `part`.
    pub fn apply(
        &self,
        type_id: &str,
        instance_id: &str,
        params: &Value,
        part: Part,
    ) -> Result<Part, CustomFeatureError> {
        let feature = self
            .get(type_id)
            .ok_or_else(|| CustomFeatureError::UnknownType(type_id.to_owned()))?;
        part.apply_custom_feature(feature, instance_id, params)
    }
}

impl Part {
    /// Custom feature instances attached to this part.
    pub fn custom_features(&self) -> &[CustomFeatureInstance] {
        &self.custom_features
    }

    /// Apply a [`CustomFeature`] onto this part, validating `params` against its schema
    /// and recording a [`CustomFeatureInstance`] grouping every lowered record it adds.
    pub fn apply_custom_feature(
        self,
        feature: &dyn CustomFeature,
        instance_id: &str,
        params: &Value,
    ) -> Result<Self, CustomFeatureError> {
        if !is_valid_custom_feature_id(instance_id) || instance_id.contains('/') {
            return Err(CustomFeatureError::InvalidInstanceId(
                instance_id.to_owned(),
            ));
        }
        let qualified_instance_id = format!("{}/{instance_id}", self.name());
        if !is_valid_custom_feature_id(&qualified_instance_id) {
            return Err(CustomFeatureError::InvalidInstanceId(qualified_instance_id));
        }
        if self
            .custom_features
            .iter()
            .any(|cf| cf.id == qualified_instance_id)
        {
            return Err(CustomFeatureError::DuplicateInstanceId(
                qualified_instance_id,
            ));
        }

        let schema = feature.schema();
        let validated = schema.validate_params(params)?;
        let before_count = self.features().len();

        let mut next = feature.apply(instance_id, &validated, self)?;
        let member_records: Vec<String> = next.features()[before_count..]
            .iter()
            .map(|f| f.id.qualified())
            .collect();

        next.custom_features.push(CustomFeatureInstance {
            id: qualified_instance_id,
            type_id: schema.type_id,
            version: schema.version,
            display_name: schema.display_name,
            params: validated,
            member_records,
            suppressed: false,
        });
        Ok(next)
    }
}

pub(crate) fn param_f64(
    params: &BTreeMap<String, Value>,
    key: &str,
) -> Result<f64, CustomFeatureError> {
    params
        .get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .ok_or_else(|| {
            CustomFeatureError::InvalidParam(CustomFeatureParamError::new(
                key,
                "expected finite number",
            ))
        })
}

pub(crate) fn param_str<'a>(
    params: &'a BTreeMap<String, Value>,
    key: &str,
) -> Result<&'a str, CustomFeatureError> {
    params.get(key).and_then(Value::as_str).ok_or_else(|| {
        CustomFeatureError::InvalidParam(CustomFeatureParamError::new(key, "expected string"))
    })
}
