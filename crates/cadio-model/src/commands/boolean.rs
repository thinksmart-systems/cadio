//! Body operands for Boolean operations and journalled cuts.
use super::{boolean_word, default_operation};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Both operands are explicit in a recorded cut.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CutBodiesParams {
    pub target: String,
    pub tool: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BooleanParams {
    /// The body that is kept.
    pub a: String,
    /// The body it is combined with.
    pub b: String,
    /// `union`, `difference` or `intersection`.
    #[serde(default = "default_operation")]
    #[schemars(title = "Operation")]
    pub operation: String,
    /// Optional pre-boolean fuzzy alignment tolerance (`> 0.0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fuzzy_tolerance: Option<f64>,
    /// Additional tool bodies for multi-body boolean (`general_fuse_many`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
}

impl BooleanParams {
    /// Operand order for evaluation, dependency tracking and replay.
    pub fn inputs(&self) -> impl Iterator<Item = &str> {
        [self.a.as_str(), self.b.as_str()]
            .into_iter()
            .chain(self.tools.iter().map(String::as_str))
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        if self.a == self.b {
            return Err("a body cannot be combined with itself".to_owned());
        }
        if let Some(ft) = self.fuzzy_tolerance
            && (!ft.is_finite() || ft <= 0.0)
        {
            return Err(format!(
                "`fuzzy_tolerance` is {ft}; fuzzy tolerance must be finite and positive"
            ));
        }
        let mut seen = std::collections::BTreeSet::from([&self.b]);
        for tool in &self.tools {
            if tool.trim().is_empty() {
                return Err("boolean `tools` cannot contain an empty body name".to_owned());
            }
            if tool == &self.a {
                return Err("a body cannot be combined with itself".to_owned());
            }
            if !seen.insert(tool) {
                return Err("a boolean needs distinct input bodies".to_owned());
            }
        }
        boolean_word(&self.operation).map(|_| ())
    }
}
