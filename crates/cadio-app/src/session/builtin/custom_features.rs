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
    /// Path to a `.rs` DSL package file, `.rs` package directory, or `.wasm` compute plugin on
    /// disk (subject to `allow_paths`).
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Optional relative `.rs` entry file inside a local package directory when `path` is a folder.
    #[serde(default)]
    pub entry: Option<String>,
    /// Remote HTTPS URL to a `.rs` custom feature package (requires `sha256` pin).
    #[serde(default)]
    pub url: Option<String>,
    /// Git repository URL (`https://` or `git://`) containing a `.rs` package (requires
    /// `git_ref`, `git_path`, and `sha256` pin).
    #[serde(default)]
    pub git: Option<String>,
    /// Pinned Git commit SHA or tag when loading via `git`.
    #[serde(default)]
    pub git_ref: Option<String>,
    /// Relative `.rs` file path inside the Git repository when loading via `git`.
    #[serde(default)]
    pub git_path: Option<String>,
    /// Expected 64-hex SHA-256 digest pin (mandatory for `url`/`git`; verified when supplied for
    /// `source`, `path`, or `wasm_base64`).
    #[serde(default)]
    pub sha256: Option<String>,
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
        + usize::from(params.wasm_base64.is_some())
        + usize::from(params.url.is_some())
        + usize::from(params.git.is_some());
    if supplied != 1 {
        return Err(CommandError::Refused(
            "provide exactly one of `source`, `path`, `wasm_base64`, `url`, or `git`".to_owned(),
        ));
    }

    let has_wasm_limits = params.max_fuel.is_some()
        || params.max_memory_bytes.is_some()
        || params.timeout_ms.is_some();

    if params.git.is_none() && (params.git_ref.is_some() || params.git_path.is_some()) {
        return Err(CommandError::InvalidParams(
            "`git_ref` and `git_path` apply only when `git` is supplied".to_owned(),
        ));
    }
    if params.path.is_none() && params.entry.is_some() {
        return Err(CommandError::InvalidParams(
            "`entry` applies only when loading from a local directory `path`".to_owned(),
        ));
    }

    if let Some(source) = params.source {
        if has_wasm_limits {
            return Err(CommandError::InvalidParams(
                "max_fuel/max_memory_bytes/timeout_ms apply only to `.wasm` modules".to_owned(),
            ));
        }
        if let Some(pin) = params.sha256.as_deref() {
            crate::plugins::verify_sha256(source.as_bytes(), pin)
                .map_err(|err| CommandError::Refused(err.to_string()))?;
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
        if let Some(pin) = params.sha256.as_deref() {
            crate::plugins::verify_sha256(&bytes, pin)
                .map_err(|err| CommandError::Refused(err.to_string()))?;
        }
        return session
            .register_custom_feature_wasm(&bytes, limits)
            .map_err(|err| CommandError::Refused(err.to_string()));
    }

    if let Some(url) = params.url {
        if has_wasm_limits {
            return Err(CommandError::InvalidParams(
                "max_fuel/max_memory_bytes/timeout_ms apply only to `.wasm` modules".to_owned(),
            ));
        }
        let sha256 = params.sha256.ok_or_else(|| {
            CommandError::InvalidParams(
                "remote `url` package registration requires a mandatory `sha256` digest pin"
                    .to_owned(),
            )
        })?;
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (url, sha256);
            return Err(CommandError::Refused(
                "remote URL package loading is unavailable in the browser build; pass inline `source`"
                    .to_owned(),
            ));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let source = crate::plugins::PackageSource::HttpsUrl { url, sha256 };
            let policy = session.custom_feature_plugin_host().load_policy().clone();
            return session
                .custom_feature_plugin_host_mut()
                .load_pinned_package(&source, &policy)
                .map_err(|err| CommandError::Refused(err.to_string()));
        }
    }

    if let Some(repo_url) = params.git {
        if has_wasm_limits {
            return Err(CommandError::InvalidParams(
                "max_fuel/max_memory_bytes/timeout_ms apply only to `.wasm` modules".to_owned(),
            ));
        }
        let git_ref = params.git_ref.ok_or_else(|| {
            CommandError::InvalidParams(
                "`git` package registration requires a pinned `git_ref` (commit SHA or tag)"
                    .to_owned(),
            )
        })?;
        let file_path = params.git_path.ok_or_else(|| {
            CommandError::InvalidParams(
                "`git` package registration requires a relative `git_path` to the `.rs` file"
                    .to_owned(),
            )
        })?;
        let sha256 = params.sha256.ok_or_else(|| {
            CommandError::InvalidParams(
                "`git` package registration requires a mandatory `sha256` digest pin".to_owned(),
            )
        })?;
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (repo_url, git_ref, file_path, sha256);
            return Err(CommandError::Refused(
                "Git package loading is unavailable in the browser build; pass inline `source`"
                    .to_owned(),
            ));
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let source = crate::plugins::PackageSource::Git {
                repo_url,
                git_ref,
                file_path,
                sha256,
            };
            let policy = session.custom_feature_plugin_host().load_policy().clone();
            return session
                .custom_feature_plugin_host_mut()
                .load_pinned_package(&source, &policy)
                .map_err(|err| CommandError::Refused(err.to_string()));
        }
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
        let _ = (has_wasm_limits, params.entry, params.sha256);
        Err(CommandError::Refused(format!(
            "cannot read plugin file `{raw_path}` from local disk in the browser build; pass inline `source` or `wasm_base64`"
        )))
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let path = std::path::Path::new(&raw_path);
        if path.is_dir() {
            if has_wasm_limits {
                return Err(CommandError::InvalidParams(
                    "max_fuel/max_memory_bytes/timeout_ms apply only to `.wasm` modules".to_owned(),
                ));
            }
            let resolved =
                crate::plugins::loader::resolve_directory_rs_entry(path, params.entry.as_deref())
                    .map_err(|err| CommandError::Refused(err.to_string()))?;
            let bytes = std::fs::read(&resolved).map_err(|err| {
                CommandError::Refused(format!("cannot read `{}`: {err}", resolved.display()))
            })?;
            if let Some(pin) = params.sha256.as_deref() {
                crate::plugins::verify_sha256(&bytes, pin)
                    .map_err(|err| CommandError::Refused(err.to_string()))?;
            }
            let text = String::from_utf8(bytes).map_err(|_| {
                CommandError::Refused(format!(
                    "`{}` is not valid UTF-8 `.rs` source",
                    resolved.display()
                ))
            })?;
            return session
                .register_custom_feature_dsl(&text)
                .map_err(|err| CommandError::Refused(err.to_string()));
        }
        if params.entry.is_some() {
            return Err(CommandError::InvalidParams(
                "`entry` may only be set when `path` is a directory".to_owned(),
            ));
        }

        let bytes = std::fs::read(path)
            .map_err(|err| CommandError::Refused(format!("cannot read `{raw_path}`: {err}")))?;
        if let Some(pin) = params.sha256.as_deref() {
            crate::plugins::verify_sha256(&bytes, pin)
                .map_err(|err| CommandError::Refused(err.to_string()))?;
        }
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
