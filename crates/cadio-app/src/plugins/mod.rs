//! Unified Custom Feature Package Host (`cadio-app` only):
//! - **Primary backend**: open-source `.rs` DSL custom feature packages evaluated directly by
//!   `cadio-design` (`dsl_package.rs`), zero compile step, source-inspectable and agent-editable.
//! - **Optional secondary backend**: zero-import sandboxed `.wasm` compute modules evaluated by
//!   pure-Rust `wasmi` (`wasm_sandbox.rs`) with enforced fuel, memory, timeout, and output bounds.

pub mod abi;
pub mod dsl_package;
pub mod wasm_sandbox;

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use cadio_model::{CustomFeatureInstance, CustomFeatureSchema, Record};
use serde_json::Value;

pub use abi::{
    CustomFeaturePackageInfo, PackageParamKind, PackageParamSchema, PackageRuntime, PackageSchema,
    PluginError, WASM_ABI_VERSION, WasmBuildRequest, WasmBuildResponse, WasmBuildStatus,
    WasmGeometryOp, WasmSandboxLimits,
};
pub use dsl_package::DslFeaturePackage;
pub use wasm_sandbox::CompiledWasmPlugin;

/// Bundled first-class open-source `.rs` DSL custom feature package (`cadio.dsl/mounting_gusset`).
pub const EMBEDDED_MOUNTING_GUSSET_DSL: &str =
    include_str!("../../assets/plugins/mounting_gusset.rs");

/// Bundled open-source `.rs` DSL cantilever snap-fit latch (`cadio.dsl/snap_fit_hook`).
pub const EMBEDDED_SNAP_FIT_HOOK_DSL: &str = include_str!("../../assets/plugins/snap_fit_hook.rs");

/// Bundled open-source `.rs` DSL enclosure ventilation grille (`cadio.dsl/vent_grille`).
pub const EMBEDDED_VENT_GRILLE_DSL: &str = include_str!("../../assets/plugins/vent_grille.rs");

/// Bundled open-source `.rs` DSL flanged bearing housing (`cadio.dsl/bearing_boss`).
pub const EMBEDDED_BEARING_BOSS_DSL: &str = include_str!("../../assets/plugins/bearing_boss.rs");

/// Bundled open-source `.rs` DSL stiffened rib-web plate (`cadio.dsl/rib_web`).
pub const EMBEDDED_RIB_WEB_DSL: &str = include_str!("../../assets/plugins/rib_web.rs");

/// Bundled open-source `.rs` DSL screw-mounted cable clip (`cadio.dsl/cable_clip`).
pub const EMBEDDED_CABLE_CLIP_DSL: &str = include_str!("../../assets/plugins/cable_clip.rs");

/// Bundled open-source `.rs` DSL heavy-duty rounded mounting lug (`cadio.dsl/mounting_lug`).
pub const EMBEDDED_MOUNTING_LUG_DSL: &str = include_str!("../../assets/plugins/mounting_lug.rs");

/// Bundled open-source `.rs` DSL analytic helical coil spring (`cadio.dsl/coil_spring`).
pub const EMBEDDED_COIL_SPRING_DSL: &str = include_str!("../../assets/plugins/coil_spring.rs");

/// Official open-source `.rs` DSL custom feature package catalog shipped with Cadio.
pub const BUNDLED_DSL_PACKAGES: &[(&str, &str)] = &[
    ("mounting_gusset.rs", EMBEDDED_MOUNTING_GUSSET_DSL),
    ("snap_fit_hook.rs", EMBEDDED_SNAP_FIT_HOOK_DSL),
    ("vent_grille.rs", EMBEDDED_VENT_GRILLE_DSL),
    ("bearing_boss.rs", EMBEDDED_BEARING_BOSS_DSL),
    ("rib_web.rs", EMBEDDED_RIB_WEB_DSL),
    ("cable_clip.rs", EMBEDDED_CABLE_CLIP_DSL),
    ("mounting_lug.rs", EMBEDDED_MOUNTING_LUG_DSL),
    ("coil_spring.rs", EMBEDDED_COIL_SPRING_DSL),
];

/// Bundled reference zero-import `.wasm` compute plugin (`cadio.wasm/finned_heatsink`).
pub const EMBEDDED_FINNED_HEATSINK_WASM: &[u8] =
    include_bytes!("../../assets/plugins/finned_heatsink.wasm");

static DEFAULT_DSL_PACKAGES: LazyLock<Vec<Arc<DslFeaturePackage>>> = LazyLock::new(|| {
    BUNDLED_DSL_PACKAGES
        .iter()
        .map(|(file_name, source)| {
            Arc::new(
                DslFeaturePackage::from_source(source).unwrap_or_else(|err| {
                    panic!("embedded {file_name} package invalid: {err}");
                }),
            )
        })
        .collect()
});

static DEFAULT_WASM_HEATSINK: LazyLock<Arc<CompiledWasmPlugin>> = LazyLock::new(|| {
    Arc::new(
        CompiledWasmPlugin::from_bytes(EMBEDDED_FINNED_HEATSINK_WASM, WasmSandboxLimits::default())
            .unwrap_or_else(|err| panic!("embedded finned_heatsink.wasm plugin invalid: {err}")),
    )
});

#[derive(Clone, Debug)]
enum RegisteredPackage {
    Dsl(Arc<DslFeaturePackage>),
    Wasm(Arc<CompiledWasmPlugin>),
}

impl RegisteredPackage {
    fn schema(&self) -> &PackageSchema {
        match self {
            Self::Dsl(pkg) => &pkg.schema,
            Self::Wasm(wasm) => &wasm.schema,
        }
    }

    fn runtime(&self) -> PackageRuntime {
        match self {
            Self::Dsl(_) => PackageRuntime::Dsl,
            Self::Wasm(_) => PackageRuntime::Wasm,
        }
    }

    fn info(&self) -> CustomFeaturePackageInfo {
        let schema = self.schema();
        match self {
            Self::Dsl(pkg) => CustomFeaturePackageInfo {
                type_id: schema.type_id.clone(),
                version: schema.version.clone(),
                display_name: schema.display_name.clone(),
                category: schema.category.clone(),
                runtime: PackageRuntime::Dsl,
                sha256: pkg.sha256.clone(),
                units: schema.unit_map(),
                limits: None,
                source: Some(pkg.source.clone()),
            },
            Self::Wasm(wasm) => CustomFeaturePackageInfo {
                type_id: schema.type_id.clone(),
                version: schema.version.clone(),
                display_name: schema.display_name.clone(),
                category: schema.category.clone(),
                runtime: PackageRuntime::Wasm,
                sha256: wasm.sha256.clone(),
                units: schema.unit_map(),
                limits: Some(wasm.limits),
                source: None,
            },
        }
    }
}

/// Deterministic host registry of `.rs` DSL packages and optional `.wasm` compute modules.
#[derive(Clone, Debug, Default)]
pub struct CustomFeaturePluginHost {
    packages: BTreeMap<String, RegisteredPackage>,
}

impl CustomFeaturePluginHost {
    /// Empty host with zero packages registered (useful for portable-replay testing).
    pub fn empty() -> Self {
        Self::default()
    }

    /// Host pre-populated with Cadio's official open-source `.rs` DSL seed library
    /// (`cadio.dsl/*`) and reference `.wasm` compute (`finned_heatsink`) package via cheap
    /// process-wide `LazyLock` clones.
    pub fn with_defaults() -> Self {
        let mut host = Self::default();
        for pkg in DEFAULT_DSL_PACKAGES.iter() {
            let dsl = Arc::clone(pkg);
            host.packages
                .insert(dsl.schema.type_id.clone(), RegisteredPackage::Dsl(dsl));
        }
        let wasm = Arc::clone(&DEFAULT_WASM_HEATSINK);
        host.packages
            .insert(wasm.schema.type_id.clone(), RegisteredPackage::Wasm(wasm));
        host
    }

    /// Validate and register an open-source `.rs` DSL custom feature package.
    pub fn register_dsl_source(
        &mut self,
        source: &str,
    ) -> Result<CustomFeaturePackageInfo, PluginError> {
        let pkg = Arc::new(DslFeaturePackage::from_source(source)?);
        let entry = RegisteredPackage::Dsl(pkg);
        let info = entry.info();
        self.packages.insert(info.type_id.clone(), entry);
        Ok(info)
    }

    /// Validate and register a zero-import sandboxed `.wasm` compute custom feature module.
    pub fn register_wasm_bytes(
        &mut self,
        wasm_bytes: &[u8],
        limits: WasmSandboxLimits,
    ) -> Result<CustomFeaturePackageInfo, PluginError> {
        let compiled = Arc::new(CompiledWasmPlugin::from_bytes(wasm_bytes, limits)?);
        let entry = RegisteredPackage::Wasm(compiled);
        let info = entry.info();
        self.packages.insert(info.type_id.clone(), entry);
        Ok(info)
    }

    /// Whether `type_id` is registered in this plugin host (`.rs` DSL or `.wasm`).
    pub fn contains(&self, type_id: &str) -> bool {
        self.packages.contains_key(type_id)
    }

    /// Return the execution backend for `type_id`, if registered in this host.
    pub fn runtime_of(&self, type_id: &str) -> Option<PackageRuntime> {
        self.packages.get(type_id).map(RegisteredPackage::runtime)
    }

    /// Return the canonical [`CustomFeatureSchema`] for `type_id`, if registered in this host.
    pub fn schema(&self, type_id: &str) -> Option<CustomFeatureSchema> {
        self.packages
            .get(type_id)
            .map(|entry| entry.schema().to_custom_feature_schema())
    }

    /// Return the explicit display unit declared for `(type_id, param_name)`, if any.
    pub fn param_unit(&self, type_id: &str, param_name: &str) -> Option<String> {
        self.packages
            .get(type_id)
            .and_then(|entry| entry.schema().unit_map().get(param_name).cloned())
    }

    /// Return all registered package schemas in deterministic `type_id` order.
    pub fn schemas(&self) -> Vec<CustomFeatureSchema> {
        self.packages
            .values()
            .map(|entry| entry.schema().to_custom_feature_schema())
            .collect()
    }

    /// Return rich package summaries (runtime, sha256, units, limits, inspectable DSL source).
    pub fn package_infos(&self) -> Vec<CustomFeaturePackageInfo> {
        self.packages
            .values()
            .map(RegisteredPackage::info)
            .collect()
    }

    /// Validate `params`, run the owning `.rs` DSL or `.wasm` backend, and lower into a
    /// [`CustomFeatureInstance`] paired with ordinary scoped [`Record`] entries.
    pub fn lower(
        &self,
        type_id: &str,
        instance_id: &str,
        params: &Value,
    ) -> Result<(CustomFeatureInstance, Vec<Record>), PluginError> {
        let entry = self
            .packages
            .get(type_id)
            .ok_or_else(|| PluginError::InvalidSchema(format!("unknown package `{type_id}`")))?;
        let model_schema = entry.schema().to_custom_feature_schema();
        let validated = model_schema
            .validate_params(params)
            .map_err(|err| PluginError::InvalidSchema(err.to_string()))?;

        let records = match entry {
            RegisteredPackage::Dsl(pkg) => pkg.lower(instance_id, &validated)?,
            RegisteredPackage::Wasm(wasm) => wasm.lower(instance_id, &validated)?,
        };
        let member_records = records.iter().map(|r| r.id.clone()).collect();
        let inst = CustomFeatureInstance {
            id: instance_id.to_owned(),
            type_id: model_schema.type_id,
            version: model_schema.version,
            display_name: model_schema.display_name,
            params: validated,
            member_records,
            suppressed: false,
        };
        Ok((inst, records))
    }
}
