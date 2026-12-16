//! Commands for discovering, applying, editing, and suppressing custom features.

use cadio_model::{CustomFeatureInstance, CustomFeatureSchema};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::command::command;
use super::super::{Command, CommandError, Group};
use super::NoParams;

#[derive(Debug, Serialize, JsonSchema)]
pub struct CustomFeatureCatalog {
    pub features: Vec<CustomFeatureSchema>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyCustomFeatureParams {
    /// Namespaced custom feature type id (e.g. `cadio.std/counterbore_hole`).
    pub type_id: String,
    /// Optional stable instance id; auto-assigned when omitted.
    #[serde(default)]
    pub id: Option<String>,
    /// Parameter values matching the feature's schema; omitted fields take defaults.
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditCustomFeatureParams {
    /// Instance id of the custom feature to re-evaluate.
    pub id: String,
    /// Parameter overrides merged onto the existing instance parameters.
    pub params: Value,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetCustomFeatureSuppressedParams {
    /// Instance id of the custom feature.
    pub id: String,
    /// Whether to suppress (`true`) or unsuppress (`false`) all member records.
    pub suppressed: bool,
}

pub(super) fn custom_features(commands: &mut Vec<Command>) {
    commands.extend([
        command::<NoParams, CustomFeatureCatalog>(
            "doc.list_custom_features",
            "List custom features",
            "List registered custom feature schemas and their typed parameters",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(CustomFeatureCatalog {
                    features: ctx.session.list_custom_feature_schemas(),
                })
            },
        ),
        command::<ApplyCustomFeatureParams, CustomFeatureInstance>(
            "doc.apply_custom_feature",
            "Apply custom feature",
            "Apply a registered custom feature and group its lowered records",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .apply_custom_feature(
                        ctx.registry,
                        &params.type_id,
                        params.id.as_deref(),
                        params.params,
                    )
                    .map_err(CommandError::Refused)
            },
        ),
        command::<EditCustomFeatureParams, CustomFeatureInstance>(
            "doc.edit_custom_feature",
            "Edit custom feature",
            "Update parameters of an existing custom feature and regenerate its geometry",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .edit_custom_feature(ctx.registry, &params.id, params.params)
                    .map_err(CommandError::Refused)
            },
        ),
        command::<SetCustomFeatureSuppressedParams, CustomFeatureInstance>(
            "doc.set_custom_feature_suppressed",
            "Suppress custom feature",
            "Suppress or unsuppress an entire custom feature instance",
            Group::Modify,
            None,
            |ctx, params| {
                ctx.session
                    .set_custom_feature_suppressed(ctx.registry, &params.id, params.suppressed)
                    .map_err(CommandError::Refused)
            },
        ),
    ]);
}
