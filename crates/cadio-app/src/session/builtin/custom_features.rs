//! Commands for discovering, registering, applying, editing, and suppressing custom features
//! (open-source `.rs` DSL feature packages, optional zero-import `.wasm` compute modules,
//! and compiled-in reference custom features).

use cadio_model::{CustomFeatureInstance, CustomFeatureSchema};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::plugins::{CustomFeaturePackageInfo, WasmSandboxLimits};

use super::super::command::command;
use super::super::{Command, CommandError, Group};
use super::NoParams;

#[derive(Debug, Serialize, JsonSchema)]
pub struct CustomFeatureCatalog {
    pub features: Vec<CustomFeatureSchema>,
    pub packages: Vec<CustomFeaturePackageInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RegisterCustomFeatureParams {
    /// Inline readable `.rs` DSL custom feature package source (first-class primary backend).
    #[serde(default)]
    pub source: Option<String>,
    /// Path to a `.rs` DSL package or `.wasm` compute plugin file on disk (subject to `allow_paths`).
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Inline base64-encoded `.wasm` compute module bytes (works on native and browser `wasm32`).
    #[serde(default)]
    pub wasm_base64: Option<String>,
    /// Optional Wasm fuel/step cap override (`1_000..=50_000_000`).
    #[serde(default)]
    pub max_fuel: Option<u64>,
    /// Optional Wasm linear-memory cap override in bytes (`65_536..=16_777_216`).
    #[serde(default)]
    pub max_memory_bytes: Option<usize>,
    /// Optional Wasm cooperative execution timeout override in milliseconds (`1..=2_000`).
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyCustomFeatureParams {
    /// Namespaced custom feature type id (e.g. `cadio.dsl/mounting_gusset`, `cadio.wasm/finned_heatsink`).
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
            "List registered custom feature schemas, runtimes, and inspectable DSL package sources",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(CustomFeatureCatalog {
                    features: ctx.session.list_custom_feature_schemas(),
                    packages: ctx.session.list_custom_feature_packages(),
                })
            },
        ),
        command::<RegisterCustomFeatureParams, CustomFeaturePackageInfo>(
            "doc.register_custom_feature",
            "Register custom feature",
            "Register and validate a `.rs` DSL feature package or sandboxed `.wasm` compute module",
            Group::Modify,
            None,
            |ctx, params| register_custom_feature(ctx.session, params),
        )
        .off_tile(),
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

fn register_custom_feature(
    session: &mut super::super::Session,
    params: RegisterCustomFeatureParams,
) -> Result<CustomFeaturePackageInfo, CommandError> {
    let supplied = usize::from(params.source.is_some())
        + usize::from(params.path.is_some())
        + usize::from(params.wasm_base64.is_some());
    if supplied != 1 {
        return Err(CommandError::Refused(
            "provide exactly one of `source`, `path`, or `wasm_base64`".to_owned(),
        ));
    }

    let has_wasm_limits = params.max_fuel.is_some()
        || params.max_memory_bytes.is_some()
        || params.timeout_ms.is_some();

    if let Some(source) = params.source {
        if has_wasm_limits {
            return Err(CommandError::InvalidParams(
                "max_fuel/max_memory_bytes/timeout_ms apply only to `.wasm` modules".to_owned(),
            ));
        }
        return session
            .register_custom_feature_dsl(&source)
            .map_err(|err| CommandError::Refused(err.to_string()));
    }

    if let Some(encoded) = params.wasm_base64 {
        let limits = WasmSandboxLimits::validated(
            params.max_fuel,
            params.max_memory_bytes,
            params.timeout_ms,
        )
        .map_err(|err| CommandError::InvalidParams(err.to_string()))?;
        let bytes = crate::agent::decode_base64(&encoded)
            .map_err(|err| CommandError::InvalidParams(format!("invalid wasm_base64: {err}")))?;
        return session
            .register_custom_feature_wasm(&bytes, limits)
            .map_err(|err| CommandError::Refused(err.to_string()));
    }

    let raw_path = params
        .path
        .ok_or_else(|| CommandError::InvalidParams("missing `path`".to_owned()))?;
    if raw_path.trim().is_empty() {
        return Err(CommandError::InvalidParams(
            "`path` must not be blank".to_owned(),
        ));
    }

    #[cfg(target_arch = "wasm32")]
    {
        let _ = has_wasm_limits;
        Err(CommandError::Refused(format!(
            "cannot read plugin file `{raw_path}` from local disk in the browser build; pass inline `source` or `wasm_base64`"
        )))
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let path = std::path::Path::new(&raw_path);
        let bytes = std::fs::read(path)
            .map_err(|err| CommandError::Refused(format!("cannot read `{raw_path}`: {err}")))?;
        let is_wasm_ext = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("wasm"));
        let is_rs_ext = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("rs"));
        let has_wasm_magic = bytes.starts_with(b"\0asm");

        if is_wasm_ext || (!is_rs_ext && has_wasm_magic) {
            let limits = WasmSandboxLimits::validated(
                params.max_fuel,
                params.max_memory_bytes,
                params.timeout_ms,
            )
            .map_err(|err| CommandError::InvalidParams(err.to_string()))?;
            session
                .register_custom_feature_wasm(&bytes, limits)
                .map_err(|err| CommandError::Refused(err.to_string()))
        } else if is_rs_ext {
            if has_wasm_limits {
                return Err(CommandError::InvalidParams(
                    "max_fuel/max_memory_bytes/timeout_ms apply only to `.wasm` modules".to_owned(),
                ));
            }
            let text = String::from_utf8(bytes).map_err(|_| {
                CommandError::Refused(format!("`{raw_path}` is not valid UTF-8 `.rs` source"))
            })?;
            session
                .register_custom_feature_dsl(&text)
                .map_err(|err| CommandError::Refused(err.to_string()))
        } else {
            Err(CommandError::Refused(format!(
                "unsupported custom feature file `{raw_path}`; expected a `.rs` DSL package or `.wasm` compute module"
            )))
        }
    }
}
