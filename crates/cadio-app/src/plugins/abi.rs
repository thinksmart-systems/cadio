//! Unified schema, sandbox policy, and pure-modeling record lowering shared by both
//! first-class `.rs` DSL custom feature packages and optional zero-import `.wasm` modules.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use cadio_model::{
    CustomFeatureParam, CustomFeatureParamKind, CustomFeatureSchema, Record, SourceLocation,
    is_valid_custom_feature_type_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Supported Wasm custom-feature ABI version (`cadio_cf_v1`).
pub const WASM_ABI_VERSION: u32 = 1;

/// Maximum `.wasm` binary size accepted by the host (`4 MiB`).
pub const MAX_WASM_MODULE_BYTES: usize = 4 * 1024 * 1024;
/// Maximum `.rs` DSL package source size accepted by the host (`512 KiB`).
pub const MAX_DSL_SOURCE_BYTES: usize = 512 * 1024;
/// Maximum geometry ops emitted by a single custom feature evaluation.
pub const MAX_PACKAGE_OPS: usize = 64;
/// Maximum 2D vertices allowed in a single `ProfileExtrude` op.
pub const MAX_PROFILE_POINTS: usize = 512;

/// Default Wasm fuel/step limit per plugin invocation.
pub const DEFAULT_WASM_MAX_FUEL: u64 = 10_000_000;
/// Minimum allowed Wasm fuel limit override.
pub const MIN_WASM_MAX_FUEL: u64 = 1_000;
/// Hard ceiling for Wasm fuel limit override.
pub const HARD_MAX_WASM_FUEL: u64 = 50_000_000;

/// Default Wasm linear-memory cap (`4 MiB`).
pub const DEFAULT_WASM_MAX_MEMORY_BYTES: usize = 4 * 1024 * 1024;
/// Minimum allowed Wasm linear-memory cap (`64 KiB` = 1 Wasm page).
pub const MIN_WASM_MAX_MEMORY_BYTES: usize = 64 * 1024;
/// Hard ceiling for Wasm linear-memory cap (`16 MiB`).
pub const HARD_MAX_WASM_MEMORY_BYTES: usize = 16 * 1024 * 1024;

/// Default Wasm cooperative execution timeout (`250 ms`).
pub const DEFAULT_WASM_TIMEOUT_MS: u64 = 250;
/// Hard ceiling for Wasm execution timeout (`2_000 ms`).
pub const HARD_MAX_WASM_TIMEOUT_MS: u64 = 2_000;

/// Default maximum UTF-8 JSON output bytes read from guest linear memory (`256 KiB`).
pub const DEFAULT_WASM_MAX_OUTPUT_BYTES: usize = 256 * 1024;
/// Hard ceiling for UTF-8 JSON output bytes (`1 MiB`).
pub const HARD_MAX_WASM_OUTPUT_BYTES: usize = 1024 * 1024;

/// Execution backend kind of a registered custom feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PackageRuntime {
    /// Open-source `.rs` DSL feature package evaluated directly by `cadio-design`.
    Dsl,
    /// Sandboxed zero-import `.wasm` compute module evaluated by `wasmi`.
    Wasm,
    /// Compiled-in Rust reference custom feature from `cadio-design`.
    Builtin,
}

impl PackageRuntime {
    /// Compact uppercase badge text rendered in Focus Create and Focus Inspector.
    pub fn badge(self) -> &'static str {
        match self {
            Self::Dsl => "DSL",
            Self::Wasm => "WASM",
            Self::Builtin => "STD",
        }
    }
}

/// Typed parameter kinds supported by custom feature packages (`.rs` DSL and `.wasm`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PackageParamKind {
    Length,
    Angle,
    Count,
    Bool,
}

/// One typed parameter descriptor declared by a `.rs` DSL or `.wasm` custom feature package.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PackageParamSchema {
    pub id: String,
    pub label: String,
    pub kind: PackageParamKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    pub default: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Validated metadata and parameter schema shared across `.rs` DSL and `.wasm` packages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PackageSchema {
    #[serde(default = "default_abi_version")]
    pub abi_version: u32,
    pub type_id: String,
    pub version: String,
    pub display_name: String,
    pub category: String,
    pub summary: String,
    pub params: Vec<PackageParamSchema>,
}

fn default_abi_version() -> u32 {
    WASM_ABI_VERSION
}

/// Bounded sandbox execution policy for `.wasm` compute modules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WasmSandboxLimits {
    pub max_fuel: u64,
    pub max_memory_bytes: usize,
    pub timeout_ms: u64,
    pub max_output_bytes: usize,
}

impl Default for WasmSandboxLimits {
    fn default() -> Self {
        Self {
            max_fuel: DEFAULT_WASM_MAX_FUEL,
            max_memory_bytes: DEFAULT_WASM_MAX_MEMORY_BYTES,
            timeout_ms: DEFAULT_WASM_TIMEOUT_MS,
            max_output_bytes: DEFAULT_WASM_MAX_OUTPUT_BYTES,
        }
    }
}

impl WasmSandboxLimits {
    /// Validate caller-supplied sandbox overrides against host safety ceilings.
    pub fn validated(
        max_fuel: Option<u64>,
        max_memory_bytes: Option<usize>,
        timeout_ms: Option<u64>,
    ) -> Result<Self, PluginError> {
        let mut limits = Self::default();
        if let Some(fuel) = max_fuel {
            if !(MIN_WASM_MAX_FUEL..=HARD_MAX_WASM_FUEL).contains(&fuel) {
                return Err(PluginError::InvalidSandboxPolicy(format!(
                    "max_fuel {fuel} must be within {MIN_WASM_MAX_FUEL}..={HARD_MAX_WASM_FUEL}"
                )));
            }
            limits.max_fuel = fuel;
        }
        if let Some(mem) = max_memory_bytes {
            if !(MIN_WASM_MAX_MEMORY_BYTES..=HARD_MAX_WASM_MEMORY_BYTES).contains(&mem) {
                return Err(PluginError::InvalidSandboxPolicy(format!(
                    "max_memory_bytes {mem} must be within {MIN_WASM_MAX_MEMORY_BYTES}..={HARD_MAX_WASM_MEMORY_BYTES}"
                )));
            }
            limits.max_memory_bytes = mem;
        }
        if let Some(ms) = timeout_ms {
            if !(1..=HARD_MAX_WASM_TIMEOUT_MS).contains(&ms) {
                return Err(PluginError::InvalidSandboxPolicy(format!(
                    "timeout_ms {ms} must be within 1..={HARD_MAX_WASM_TIMEOUT_MS}"
                )));
            }
            limits.timeout_ms = ms;
        }
        if limits.max_output_bytes == 0 || limits.max_output_bytes > HARD_MAX_WASM_OUTPUT_BYTES {
            return Err(PluginError::InvalidSandboxPolicy(format!(
                "max_output_bytes {} exceeds host limit {HARD_MAX_WASM_OUTPUT_BYTES}",
                limits.max_output_bytes
            )));
        }
        Ok(limits)
    }
}

/// Public summary metadata returned by `doc.list_custom_features` and `doc.register_custom_feature`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CustomFeaturePackageInfo {
    pub type_id: String,
    pub version: String,
    pub display_name: String,
    pub category: String,
    pub runtime: PackageRuntime,
    pub sha256: String,
    pub units: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<WasmSandboxLimits>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Structured refusal reasons for custom feature package validation and sandboxed execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginError {
    InvalidSandboxPolicy(String),
    InvalidDslPackage(String),
    DslEvaluation(String),
    ModuleTooLarge { actual: usize, limit: usize },
    InvalidWasmModule(String),
    DisallowedImport { module: String, name: String },
    MissingExport(String),
    UnsupportedAbiVersion { found: i32, expected: u32 },
    FuelExhausted { limit: u64 },
    MemoryLimitExceeded { limit_bytes: usize },
    TimeoutExceeded { limit_ms: u64 },
    Trap(String),
    OutputLimitExceeded { actual: usize, limit: usize },
    MalformedOutput(String),
    InvalidSchema(String),
    InvalidRecipe(String),
    PluginRefused(String),
    InvalidDigest(String),
    DigestMismatch { expected: String, actual: String },
    DisallowedSourceConstruct { construct: String, reason: String },
    InsecureSource(String),
    PackageFetchFailed { source: String, reason: String },
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSandboxPolicy(msg) => write!(f, "invalid sandbox policy: {msg}"),
            Self::InvalidDslPackage(msg) => write!(f, "invalid .rs DSL feature package: {msg}"),
            Self::DslEvaluation(msg) => write!(f, "DSL feature evaluation failed: {msg}"),
            Self::ModuleTooLarge { actual, limit } => {
                write!(
                    f,
                    "Wasm module size {actual} bytes exceeds limit {limit} bytes"
                )
            }
            Self::InvalidWasmModule(msg) => write!(f, "invalid Wasm module: {msg}"),
            Self::DisallowedImport { module, name } => write!(
                f,
                "disallowed Wasm host import `{module}::{name}` (plugins must declare zero imports)"
            ),
            Self::MissingExport(name) => write!(f, "missing required Wasm export `{name}`"),
            Self::UnsupportedAbiVersion { found, expected } => write!(
                f,
                "unsupported Wasm plugin ABI version {found} (expected {expected})"
            ),
            Self::FuelExhausted { limit } => {
                write!(f, "Wasm plugin fuel limit exhausted ({limit} steps)")
            }
            Self::MemoryLimitExceeded { limit_bytes } => {
                write!(
                    f,
                    "Wasm plugin linear memory limit exceeded ({limit_bytes} bytes)"
                )
            }
            Self::TimeoutExceeded { limit_ms } => {
                write!(f, "Wasm plugin execution timed out after {limit_ms} ms")
            }
            Self::Trap(msg) => write!(f, "Wasm plugin trapped: {msg}"),
            Self::OutputLimitExceeded { actual, limit } => {
                write!(
                    f,
                    "Wasm plugin output size {actual} bytes exceeds limit {limit} bytes"
                )
            }
            Self::MalformedOutput(msg) => write!(f, "malformed Wasm plugin output: {msg}"),
            Self::InvalidSchema(msg) => write!(f, "invalid custom feature schema: {msg}"),
            Self::InvalidRecipe(msg) => write!(f, "invalid custom feature geometry recipe: {msg}"),
            Self::PluginRefused(msg) => write!(f, "custom feature refused parameters: {msg}"),
            Self::InvalidDigest(msg) => write!(f, "invalid SHA-256 digest pin: {msg}"),
            Self::DigestMismatch { expected, actual } => write!(
                f,
                "SHA-256 digest mismatch: expected `{expected}`, computed `{actual}`"
            ),
            Self::DisallowedSourceConstruct { construct, reason } => write!(
                f,
                "disallowed construct `{construct}` in .rs package source: {reason}"
            ),
            Self::InsecureSource(msg) => write!(f, "insecure package source refused: {msg}"),
            Self::PackageFetchFailed { source, reason } => {
                write!(f, "failed to load package from `{source}`: {reason}")
            }
        }
    }
}

impl std::error::Error for PluginError {}

impl PackageSchema {
    /// Validate schema identifiers, bounds, units, and defaults before admitting a package.
    pub fn validate(&self) -> Result<(), PluginError> {
        if self.abi_version != WASM_ABI_VERSION {
            return Err(PluginError::InvalidSchema(format!(
                "unsupported schema abi_version {} (expected {WASM_ABI_VERSION})",
                self.abi_version
            )));
        }
        if !is_valid_custom_feature_type_id(&self.type_id) || !self.type_id.contains('/') {
            return Err(PluginError::InvalidSchema(format!(
                "type_id `{}` must be a valid namespaced identifier like `ns/feature_name`",
                self.type_id
            )));
        }
        if self.type_id.starts_with("cadio.std/") {
            return Err(PluginError::InvalidSchema(format!(
                "type_id `{}` cannot override reserved built-in namespace `cadio.std/`",
                self.type_id
            )));
        }
        if self.version.trim().is_empty() {
            return Err(PluginError::InvalidSchema(
                "version must not be empty".to_owned(),
            ));
        }
        if self.display_name.trim().is_empty() {
            return Err(PluginError::InvalidSchema(
                "display_name must not be empty".to_owned(),
            ));
        }
        if self.category.trim().is_empty() {
            return Err(PluginError::InvalidSchema(
                "category must not be empty".to_owned(),
            ));
        }
        if self.summary.trim().is_empty() {
            return Err(PluginError::InvalidSchema(
                "summary must not be empty".to_owned(),
            ));
        }

        let mut seen = BTreeSet::new();
        for p in &self.params {
            if !is_valid_param_id(&p.id) {
                return Err(PluginError::InvalidSchema(format!(
                    "invalid parameter id `{}`",
                    p.id
                )));
            }
            if !seen.insert(p.id.as_str()) {
                return Err(PluginError::InvalidSchema(format!(
                    "duplicate parameter id `{}`",
                    p.id
                )));
            }
            if p.label.trim().is_empty() {
                return Err(PluginError::InvalidSchema(format!(
                    "parameter `{}` label must not be empty",
                    p.id
                )));
            }
            if let Some(lo) = p.min
                && !lo.is_finite()
            {
                return Err(PluginError::InvalidSchema(format!(
                    "parameter `{}` min must be finite",
                    p.id
                )));
            }
            if let Some(hi) = p.max
                && !hi.is_finite()
            {
                return Err(PluginError::InvalidSchema(format!(
                    "parameter `{}` max must be finite",
                    p.id
                )));
            }
            if let (Some(lo), Some(hi)) = (p.min, p.max)
                && lo > hi
            {
                return Err(PluginError::InvalidSchema(format!(
                    "parameter `{}` min ({lo}) exceeds max ({hi})",
                    p.id
                )));
            }
            if p.kind == PackageParamKind::Bool && (p.min.is_some() || p.max.is_some()) {
                return Err(PluginError::InvalidSchema(format!(
                    "bool parameter `{}` cannot declare min/max bounds",
                    p.id
                )));
            }
            if let Some(unit) = &p.unit {
                let u = unit.trim();
                match p.kind {
                    PackageParamKind::Length => {
                        if !u.is_empty() && !matches!(u, "mm" | "cm" | "m" | "in") {
                            return Err(PluginError::InvalidSchema(format!(
                                "length parameter `{}` has unsupported unit `{u}`",
                                p.id
                            )));
                        }
                    }
                    PackageParamKind::Angle => {
                        if !u.is_empty() && !matches!(u, "deg" | "°") {
                            return Err(PluginError::InvalidSchema(format!(
                                "angle parameter `{}` has unsupported unit `{u}`",
                                p.id
                            )));
                        }
                    }
                    PackageParamKind::Count | PackageParamKind::Bool => {
                        if u.len() > 16 {
                            return Err(PluginError::InvalidSchema(format!(
                                "parameter `{}` unit `{u}` is too long",
                                p.id
                            )));
                        }
                    }
                }
            }
        }

        // Verify all declared defaults pass schema validation.
        let model_schema = self.to_custom_feature_schema();
        model_schema
            .validate_params(&json!({}))
            .map_err(|err| PluginError::InvalidSchema(err.to_string()))?;
        Ok(())
    }

    /// Convert into the canonical `cadio_model::CustomFeatureSchema`.
    pub fn to_custom_feature_schema(&self) -> CustomFeatureSchema {
        CustomFeatureSchema {
            type_id: self.type_id.clone(),
            version: self.version.clone(),
            display_name: self.display_name.clone(),
            category: self.category.clone(),
            summary: self.summary.clone(),
            params: self
                .params
                .iter()
                .map(|p| CustomFeatureParam {
                    name: p.id.clone(),
                    label: p.label.clone(),
                    kind: match p.kind {
                        PackageParamKind::Length => CustomFeatureParamKind::Length,
                        PackageParamKind::Angle => CustomFeatureParamKind::Angle,
                        PackageParamKind::Count => CustomFeatureParamKind::Integer,
                        PackageParamKind::Bool => CustomFeatureParamKind::Bool,
                    },
                    default: p.default.clone(),
                    min: p.min,
                    max: p.max,
                    description: p.description.clone(),
                })
                .collect(),
        }
    }

    /// Deterministic map of `param_id -> display_unit` for Focus Inspector and `doc.list_custom_features`.
    pub fn unit_map(&self) -> BTreeMap<String, String> {
        self.params
            .iter()
            .map(|p| {
                let unit = p
                    .unit
                    .as_deref()
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| match p.kind {
                        PackageParamKind::Length => "mm".to_owned(),
                        PackageParamKind::Angle => "deg".to_owned(),
                        PackageParamKind::Count | PackageParamKind::Bool => String::new(),
                    });
                (p.id.clone(), unit)
            })
            .collect()
    }
}

/// Request JSON sent into a Wasm custom-feature plugin's `cadio_cf_build`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WasmBuildRequest<'a> {
    pub abi_version: u32,
    pub instance_id: &'a str,
    pub unit: &'a str,
    pub params: &'a BTreeMap<String, Value>,
}

/// Status returned by `cadio_cf_build`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WasmBuildStatus {
    Ok,
    Refused,
}

/// Closed-schema geometry recipe response returned by `cadio_cf_build`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WasmBuildResponse {
    pub abi_version: u32,
    pub status: WasmBuildStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub ops: Vec<WasmGeometryOp>,
}

/// Strictly allowlisted pure modeling geometry operations a Wasm plugin may emit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum WasmGeometryOp {
    ProfileExtrude {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        plane: String,
        points: Vec<[f64; 2]>,
        #[serde(default)]
        below: f64,
        above: f64,
        #[serde(default)]
        at: f64,
    },
    Box {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        width: f64,
        height: f64,
        below: f64,
        above: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plane: Option<String>,
    },
    Cylinder {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        radius: f64,
        height: f64,
    },
    Place {
        id: String,
        target: String,
        #[serde(default)]
        x: f64,
        #[serde(default)]
        y: f64,
        #[serde(default)]
        z: f64,
        #[serde(default)]
        spin: f64,
        #[serde(default)]
        tilt: f64,
        #[serde(default)]
        roll: f64,
    },
    Boolean {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        operation: String,
        a: String,
        b: String,
    },
    Cut {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        target: String,
        tool: String,
    },
    Fillet {
        id: String,
        target: String,
        radius: f64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        edges: Vec<usize>,
    },
}

/// Validate and lower a [`WasmBuildResponse`] into scoped `cadio-model` [`Record`] entries.
pub fn lower_wasm_recipe(
    type_id: &str,
    instance_id: &str,
    response: WasmBuildResponse,
) -> Result<Vec<Record>, PluginError> {
    if response.abi_version != WASM_ABI_VERSION {
        return Err(PluginError::MalformedOutput(format!(
            "build response abi_version {} != expected {WASM_ABI_VERSION}",
            response.abi_version
        )));
    }
    if response.status == WasmBuildStatus::Refused {
        let reason = response
            .reason
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "plugin refused parameters".to_owned());
        return Err(PluginError::PluginRefused(reason));
    }
    if response.ops.is_empty() {
        return Err(PluginError::InvalidRecipe(
            "plugin returned zero geometry ops".to_owned(),
        ));
    }
    if response.ops.len() > MAX_PACKAGE_OPS {
        return Err(PluginError::InvalidRecipe(format!(
            "plugin emitted {} ops (max {MAX_PACKAGE_OPS})",
            response.ops.len()
        )));
    }

    let mut records = Vec::with_capacity(response.ops.len());
    let mut created_ids: BTreeSet<String> = BTreeSet::new();
    let mut all_ids: BTreeSet<String> = BTreeSet::new();

    for op in response.ops {
        match op {
            WasmGeometryOp::ProfileExtrude {
                id,
                name,
                plane,
                points,
                below,
                above,
                at,
            } => {
                validate_local_id(&id, &mut all_ids)?;
                if !matches!(plane.as_str(), "xy" | "xz" | "yz") {
                    return Err(PluginError::InvalidRecipe(format!(
                        "op `{id}` has invalid plane `{plane}`"
                    )));
                }
                if points.len() < 3 || points.len() > MAX_PROFILE_POINTS {
                    return Err(PluginError::InvalidRecipe(format!(
                        "op `{id}` profile requires 3..={MAX_PROFILE_POINTS} points, got {}",
                        points.len()
                    )));
                }
                for [u, v] in &points {
                    require_finite(id.as_str(), "point", *u)?;
                    require_finite(id.as_str(), "point", *v)?;
                }
                require_finite(&id, "below", below)?;
                require_finite(&id, "above", above)?;
                require_finite(&id, "at", at)?;
                if below < 0.0 || above < 0.0 || below + above <= 0.0 {
                    return Err(PluginError::InvalidRecipe(format!(
                        "op `{id}` requires non-negative below/above with positive total depth"
                    )));
                }
                let scoped = scoped_id(instance_id, &id);
                let mut params = serde_json::Map::new();
                params.insert("plane".to_owned(), json!(plane));
                params.insert("points".to_owned(), json!(points));
                params.insert("below".to_owned(), json!(below));
                params.insert("above".to_owned(), json!(above));
                if at != 0.0 {
                    params.insert("at".to_owned(), json!(at));
                }
                if let Some(n) = name.filter(|s| !s.trim().is_empty()) {
                    params.insert("name".to_owned(), json!(n));
                }
                created_ids.insert(id);
                records.push(wasm_record(
                    scoped,
                    cadio_model::commands::CREATE_PROFILE,
                    Value::Object(params),
                    type_id,
                ));
            }
            WasmGeometryOp::Box {
                id,
                name,
                width,
                height,
                below,
                above,
                plane,
            } => {
                validate_local_id(&id, &mut all_ids)?;
                for (k, v) in [
                    ("width", width),
                    ("height", height),
                    ("below", below),
                    ("above", above),
                ] {
                    require_finite(&id, k, v)?;
                }
                if width <= 0.0
                    || height <= 0.0
                    || below < 0.0
                    || above < 0.0
                    || below + above <= 0.0
                {
                    return Err(PluginError::InvalidRecipe(format!(
                        "op `{id}` box dimensions must be positive"
                    )));
                }
                let mut params = serde_json::Map::new();
                params.insert("width".to_owned(), json!(width));
                params.insert("height".to_owned(), json!(height));
                params.insert("below".to_owned(), json!(below));
                params.insert("above".to_owned(), json!(above));
                if let Some(pl) = plane {
                    if !matches!(pl.as_str(), "xy" | "xz" | "yz") {
                        return Err(PluginError::InvalidRecipe(format!(
                            "op `{id}` has invalid plane `{pl}`"
                        )));
                    }
                    params.insert("plane".to_owned(), json!(pl));
                }
                if let Some(n) = name.filter(|s| !s.trim().is_empty()) {
                    params.insert("name".to_owned(), json!(n));
                }
                created_ids.insert(id.clone());
                records.push(wasm_record(
                    scoped_id(instance_id, &id),
                    cadio_model::commands::CREATE_BODY,
                    Value::Object(params),
                    type_id,
                ));
            }
            WasmGeometryOp::Cylinder {
                id,
                name,
                radius,
                height,
            } => {
                validate_local_id(&id, &mut all_ids)?;
                require_finite(&id, "radius", radius)?;
                require_finite(&id, "height", height)?;
                if radius <= 0.0 || height <= 0.0 {
                    return Err(PluginError::InvalidRecipe(format!(
                        "op `{id}` cylinder radius and height must be positive"
                    )));
                }
                let mut params = serde_json::Map::new();
                params.insert("radius".to_owned(), json!(radius));
                params.insert("height".to_owned(), json!(height));
                if let Some(n) = name.filter(|s| !s.trim().is_empty()) {
                    params.insert("name".to_owned(), json!(n));
                }
                created_ids.insert(id.clone());
                records.push(wasm_record(
                    scoped_id(instance_id, &id),
                    "doc.create_cylinder",
                    Value::Object(params),
                    type_id,
                ));
            }
            WasmGeometryOp::Place {
                id,
                target,
                x,
                y,
                z,
                spin,
                tilt,
                roll,
            } => {
                validate_local_id(&id, &mut all_ids)?;
                require_created(&id, "target", &target, &created_ids)?;
                for (k, v) in [
                    ("x", x),
                    ("y", y),
                    ("z", z),
                    ("spin", spin),
                    ("tilt", tilt),
                    ("roll", roll),
                ] {
                    require_finite(&id, k, v)?;
                }
                let mut params = serde_json::Map::new();
                params.insert("id".to_owned(), json!(scoped_id(instance_id, &target)));
                params.insert("x".to_owned(), json!(x));
                params.insert("y".to_owned(), json!(y));
                params.insert("z".to_owned(), json!(z));
                if spin != 0.0 {
                    params.insert("spin".to_owned(), json!(spin));
                }
                if tilt != 0.0 {
                    params.insert("tilt".to_owned(), json!(tilt));
                }
                if roll != 0.0 {
                    params.insert("roll".to_owned(), json!(roll));
                }
                let mut rec = wasm_record(
                    scoped_id(instance_id, &id),
                    "doc.place",
                    Value::Object(params),
                    type_id,
                );
                rec.resolved
                    .insert("target".to_owned(), vec![scoped_id(instance_id, &target)]);
                records.push(rec);
            }
            WasmGeometryOp::Boolean {
                id,
                name,
                operation,
                a,
                b,
            } => {
                validate_local_id(&id, &mut all_ids)?;
                if !matches!(operation.as_str(), "union" | "difference" | "intersection") {
                    return Err(PluginError::InvalidRecipe(format!(
                        "op `{id}` has unsupported boolean operation `{operation}`"
                    )));
                }
                require_created(&id, "a", &a, &created_ids)?;
                require_created(&id, "b", &b, &created_ids)?;
                if a == b {
                    return Err(PluginError::InvalidRecipe(format!(
                        "op `{id}` boolean operands must be distinct"
                    )));
                }
                let mut params = serde_json::Map::new();
                params.insert("a".to_owned(), json!(scoped_id(instance_id, &a)));
                params.insert("b".to_owned(), json!(scoped_id(instance_id, &b)));
                params.insert("operation".to_owned(), json!(operation));
                let _ = name;
                created_ids.insert(id.clone());
                records.push(wasm_record(
                    scoped_id(instance_id, &id),
                    cadio_model::commands::BOOLEAN,
                    Value::Object(params),
                    type_id,
                ));
            }
            WasmGeometryOp::Cut {
                id,
                name,
                target,
                tool,
            } => {
                validate_local_id(&id, &mut all_ids)?;
                require_created(&id, "target", &target, &created_ids)?;
                require_created(&id, "tool", &tool, &created_ids)?;
                if target == tool {
                    return Err(PluginError::InvalidRecipe(format!(
                        "op `{id}` cut target and tool must be distinct"
                    )));
                }
                let mut params = serde_json::Map::new();
                params.insert("target".to_owned(), json!(scoped_id(instance_id, &target)));
                params.insert("tool".to_owned(), json!(scoped_id(instance_id, &tool)));
                let _ = name;
                created_ids.insert(id.clone());
                records.push(wasm_record(
                    scoped_id(instance_id, &id),
                    cadio_model::commands::CUT,
                    Value::Object(params),
                    type_id,
                ));
            }
            WasmGeometryOp::Fillet {
                id,
                target,
                radius,
                edges,
            } => {
                validate_local_id(&id, &mut all_ids)?;
                require_created(&id, "target", &target, &created_ids)?;
                require_finite(&id, "radius", radius)?;
                if radius <= 0.0 {
                    return Err(PluginError::InvalidRecipe(format!(
                        "op `{id}` fillet radius must be positive"
                    )));
                }
                let mut params = serde_json::Map::new();
                params.insert("id".to_owned(), json!(scoped_id(instance_id, &target)));
                params.insert("radius".to_owned(), json!(radius));
                if !edges.is_empty() {
                    params.insert("edges".to_owned(), json!(edges));
                }
                let mut rec = wasm_record(
                    scoped_id(instance_id, &id),
                    cadio_model::commands::FILLET,
                    Value::Object(params),
                    type_id,
                );
                rec.resolved
                    .insert("target".to_owned(), vec![scoped_id(instance_id, &target)]);
                records.push(rec);
            }
        }
    }

    if created_ids.is_empty() {
        return Err(PluginError::InvalidRecipe(
            "plugin recipe did not create any solid geometry".to_owned(),
        ));
    }
    Ok(records)
}

/// Pure modeling command allowlist permitted in `.rs` DSL custom feature packages.
pub fn is_allowed_package_command(command: &str) -> bool {
    matches!(
        command,
        cadio_model::commands::CREATE_BODY
            | "doc.create_cylinder"
            | cadio_model::commands::CREATE_PROFILE
            | "doc.create_slot"
            | cadio_model::commands::TORUS
            | cadio_model::commands::CREATE_COIL_SPRING
            | "doc.revolve"
            | cadio_model::commands::SWEEP
            | cadio_model::commands::LOFT
            | "doc.place"
            | cadio_model::commands::BOOLEAN
            | cadio_model::commands::CUT
            | "doc.union"
            | "doc.subtract"
            | "doc.intersect"
            | "doc.cut_hole"
            | "doc.union_rod"
            | cadio_model::commands::FILLET
            | "doc.fillet_top"
            | "doc.fillet_four"
            | cadio_model::commands::FILLET_VARIABLE
            | cadio_model::commands::CHAMFER
            | cadio_model::commands::SHELL
            | cadio_model::commands::MIRROR
            | cadio_model::commands::DRAFT
            | cadio_model::commands::DATUM_PLANE
            | cadio_model::commands::DATUM_AXIS
    )
}

pub(crate) fn is_valid_param_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub(crate) fn scoped_id(instance_id: &str, local: &str) -> String {
    format!("{instance_id}__{local}")
}

fn validate_local_id(id: &str, seen: &mut BTreeSet<String>) -> Result<(), PluginError> {
    if !is_valid_param_id(id) {
        return Err(PluginError::InvalidRecipe(format!(
            "invalid local op id `{id}`"
        )));
    }
    if !seen.insert(id.to_owned()) {
        return Err(PluginError::InvalidRecipe(format!(
            "duplicate local op id `{id}`"
        )));
    }
    Ok(())
}

fn require_created(
    op_id: &str,
    field: &str,
    target: &str,
    created: &BTreeSet<String>,
) -> Result<(), PluginError> {
    if !created.contains(target) {
        return Err(PluginError::InvalidRecipe(format!(
            "op `{op_id}` field `{field}` references unknown or uncreated local id `{target}`"
        )));
    }
    Ok(())
}

fn require_finite(op_id: &str, field: &str, value: f64) -> Result<(), PluginError> {
    if !value.is_finite() {
        return Err(PluginError::InvalidRecipe(format!(
            "op `{op_id}` field `{field}` must be finite"
        )));
    }
    Ok(())
}

fn wasm_record(id: String, command: &str, params: Value, type_id: &str) -> Record {
    Record {
        id,
        command: command.to_owned(),
        params,
        resolved: BTreeMap::new(),
        at: Some(SourceLocation::new(format!("wasm:{type_id}"), 1)),
    }
}
