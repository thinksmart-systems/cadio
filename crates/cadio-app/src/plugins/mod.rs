//! Unified Custom Feature Package Host (`cadio-app` only):
//! - **Primary backend**: open-source `.rs` DSL custom feature packages evaluated directly by
//!   `cadio-design` (`dsl_package.rs`), zero compile step, source-inspectable and agent-editable.
//! - **Host-boundary loader**: SHA-256-pinned external `.rs` package loader (`loader.rs`) for
//!   local files/directories, pinned Git commits/tags, and HTTPS URLs.
//! - **Optional secondary backend**: zero-import sandboxed `.wasm` compute modules evaluated by
//!   pure-Rust `wasmi` (`wasm_sandbox.rs`) with enforced fuel, memory, timeout, and output bounds.

pub mod abi;
pub(crate) mod dsl_lex;
pub mod dsl_package;
#[cfg(not(target_arch = "wasm32"))]
pub mod loader;
pub mod wasm_sandbox;

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, OnceLock};

use cadio_model::{CustomFeatureInstance, CustomFeatureSchema, Record};
use serde_json::Value;

pub use abi::{
    CustomFeaturePackageInfo, PackageParamKind, PackageParamSchema, PackageRuntime, PackageSchema,
    PluginError, WASM_ABI_VERSION, WasmBuildRequest, WasmBuildResponse, WasmBuildStatus,
    WasmGeometryOp, WasmSandboxLimits,
};
pub use dsl_package::{
    DslFeaturePackage, normalize_sha256_pin, validate_dsl_source_safety, verify_sha256,
};
#[cfg(not(target_arch = "wasm32"))]
pub use loader::{LoadedPackageSource, PackageLoadPolicy, PackageSource, fetch_pinned_dsl_source};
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

/// Bundled open-source `.rs` DSL bolted shaft flange collar (`cadio.dsl/flange_collar`).
pub const EMBEDDED_FLANGE_COLLAR_DSL: &str = include_str!("../../assets/plugins/flange_collar.rs");

/// Bundled open-source `.rs` DSL SHCS counterbore boss (`cadio.dsl/counterbore_boss`).
pub const EMBEDDED_COUNTERBORE_BOSS_DSL: &str =
    include_str!("../../assets/plugins/counterbore_boss.rs");

/// Bundled open-source `.rs` DSL 2020/3030/4040 T-slot rail bracket (`cadio.dsl/tslot_rail_bracket`).
pub const EMBEDDED_TSLOT_RAIL_BRACKET_DSL: &str =
    include_str!("../../assets/plugins/tslot_rail_bracket.rs");

/// Bundled open-source `.rs` DSL extruded heatsink fin array (`cadio.dsl/heatsink_fin_array`).
pub const EMBEDDED_HEATSINK_FIN_ARRAY_DSL: &str =
    include_str!("../../assets/plugins/heatsink_fin_array.rs");

/// Bundled open-source `.rs` DSL NEMA stepper motor mount (`cadio.dsl/nema_motor_mount`).
pub const EMBEDDED_NEMA_MOTOR_MOUNT_DSL: &str =
    include_str!("../../assets/plugins/nema_motor_mount.rs");

/// Bundled open-source `.rs` DSL EN 60715 DIN rail snap clip (`cadio.dsl/din_rail_clip`).
pub const EMBEDDED_DIN_RAIL_CLIP_DSL: &str = include_str!("../../assets/plugins/din_rail_clip.rs");

/// Bundled open-source `.rs` DSL bulkhead wire grommet channel (`cadio.dsl/wire_grommet_channel`).
pub const EMBEDDED_WIRE_GROMMET_CHANNEL_DSL: &str =
    include_str!("../../assets/plugins/wire_grommet_channel.rs");

/// Bundled open-source `.rs` DSL scalloped rotary control knob (`cadio.dsl/knurled_knob`).
pub const EMBEDDED_KNURLED_KNOB_DSL: &str = include_str!("../../assets/plugins/knurled_knob.rs");

/// Bundled open-source `.rs` DSL linear dovetail slide rail/carriage (`cadio.dsl/dovetail_slide`).
pub const EMBEDDED_DOVETAIL_SLIDE_DSL: &str =
    include_str!("../../assets/plugins/dovetail_slide.rs");

/// Bundled open-source `.rs` DSL compliant living hinge tab (`cadio.dsl/living_hinge_tab`).
pub const EMBEDDED_LIVING_HINGE_TAB_DSL: &str =
    include_str!("../../assets/plugins/living_hinge_tab.rs");

/// Bundled open-source `.rs` DSL electronics PCB standoff tray (`cadio.dsl/pcb_standoff_grid`).
pub const EMBEDDED_PCB_STANDOFF_GRID_DSL: &str =
    include_str!("../../assets/plugins/pcb_standoff_grid.rs");

/// Bundled open-source `.rs` DSL protective optical/LiDAR sensor hood (`cadio.dsl/sensor_hood`).
pub const EMBEDDED_SENSOR_HOOD_DSL: &str = include_str!("../../assets/plugins/sensor_hood.rs");

/// Bundled open-source `.rs` DSL split-clamp stepped shaft coupler (`cadio.dsl/shaft_coupler`).
pub const EMBEDDED_SHAFT_COUPLER_DSL: &str = include_str!("../../assets/plugins/shaft_coupler.rs");

/// Official open-source `.rs` DSL custom feature package catalog shipped with Cadio (21 packages).
pub const BUNDLED_DSL_PACKAGES: &[(&str, &str)] = &[
    ("mounting_gusset.rs", EMBEDDED_MOUNTING_GUSSET_DSL),
    ("snap_fit_hook.rs", EMBEDDED_SNAP_FIT_HOOK_DSL),
    ("vent_grille.rs", EMBEDDED_VENT_GRILLE_DSL),
    ("bearing_boss.rs", EMBEDDED_BEARING_BOSS_DSL),
    ("rib_web.rs", EMBEDDED_RIB_WEB_DSL),
    ("cable_clip.rs", EMBEDDED_CABLE_CLIP_DSL),
    ("mounting_lug.rs", EMBEDDED_MOUNTING_LUG_DSL),
    ("coil_spring.rs", EMBEDDED_COIL_SPRING_DSL),
    ("flange_collar.rs", EMBEDDED_FLANGE_COLLAR_DSL),
    ("counterbore_boss.rs", EMBEDDED_COUNTERBORE_BOSS_DSL),
    ("tslot_rail_bracket.rs", EMBEDDED_TSLOT_RAIL_BRACKET_DSL),
    ("heatsink_fin_array.rs", EMBEDDED_HEATSINK_FIN_ARRAY_DSL),
    ("nema_motor_mount.rs", EMBEDDED_NEMA_MOTOR_MOUNT_DSL),
    ("din_rail_clip.rs", EMBEDDED_DIN_RAIL_CLIP_DSL),
    ("wire_grommet_channel.rs", EMBEDDED_WIRE_GROMMET_CHANNEL_DSL),
    ("knurled_knob.rs", EMBEDDED_KNURLED_KNOB_DSL),
    ("dovetail_slide.rs", EMBEDDED_DOVETAIL_SLIDE_DSL),
    ("living_hinge_tab.rs", EMBEDDED_LIVING_HINGE_TAB_DSL),
    ("pcb_standoff_grid.rs", EMBEDDED_PCB_STANDOFF_GRID_DSL),
    ("sensor_hood.rs", EMBEDDED_SENSOR_HOOD_DSL),
    ("shaft_coupler.rs", EMBEDDED_SHAFT_COUPLER_DSL),
];

/// Bundled reference zero-import `.wasm` compute plugin (`cadio.wasm/finned_heatsink`).
#[cfg(not(target_arch = "wasm32"))]
pub const EMBEDDED_FINNED_HEATSINK_WASM: &[u8] =
    include_bytes!("../../assets/plugins/finned_heatsink.wasm");

/// Raw DEFLATE-compressed `finned_heatsink.wasm` generated at build time (`493 KiB -> ~162 KiB`),
/// saving `~332 KiB` of raw `cadio_app.wasm` static bundle size and inflated lazily only on first use.
const EMBEDDED_FINNED_HEATSINK_WASM_DEFLATE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/finned_heatsink.wasm.deflate"));

const BUNDLED_WASM_HEATSINK_SCHEMA_JSON: &str = r#"{
  "abi_version": 1,
  "type_id": "cadio.wasm/finned_heatsink",
  "version": "1.0.0",
  "display_name": "Finned Heatsink",
  "category": "thermal",
  "summary": "Parametric extruded finned heatsink with drafted fins and optional M3 flange mounting holes.",
  "params": [
    {
      "id": "base_length",
      "label": "Base Length",
      "kind": "length",
      "min": 20.0,
      "max": 300.0,
      "default": 60.0,
      "unit": "mm",
      "description": "Overall heatsink length along X"
    },
    {
      "id": "base_width",
      "label": "Base Width",
      "kind": "length",
      "min": 15.0,
      "max": 200.0,
      "default": 40.0,
      "unit": "mm",
      "description": "Extrusion width along Y"
    },
    {
      "id": "base_thickness",
      "label": "Base Thickness",
      "kind": "length",
      "min": 2.0,
      "max": 30.0,
      "default": 6.0,
      "unit": "mm",
      "description": "Solid mounting base plate thickness along Z"
    },
    {
      "id": "fin_height",
      "label": "Fin Height",
      "kind": "length",
      "min": 4.0,
      "max": 120.0,
      "default": 18.0,
      "unit": "mm",
      "description": "Height of each cooling fin above the base plate"
    },
    {
      "id": "fin_thickness",
      "label": "Fin Thickness",
      "kind": "length",
      "min": 1.0,
      "max": 15.0,
      "default": 2.5,
      "unit": "mm",
      "description": "Base thickness of each cooling fin"
    },
    {
      "id": "fin_count",
      "label": "Fin Count",
      "kind": "count",
      "min": 2,
      "max": 16,
      "default": 5,
      "unit": "ea",
      "description": "Number of evenly spaced cooling fins"
    },
    {
      "id": "fin_taper_angle",
      "label": "Fin Taper Angle",
      "kind": "angle",
      "min": 0.0,
      "max": 15.0,
      "default": 2.0,
      "unit": "deg",
      "description": "Draft angle per side on each cooling fin"
    },
    {
      "id": "mounting_holes",
      "label": "Mounting Holes",
      "kind": "bool",
      "default": true,
      "unit": "",
      "description": "Include two M3 through mounting holes on the end flanges"
    }
  ]
}"#;

const BUNDLED_WASM_HEATSINK_SHA256: &str =
    "816b77d209e25551252e31abca790d2c74a375d96b46a7af2c8737ad37cdaec9";

/// Look up an official bundled `.rs` package by short slug (`bearing_boss`), filename
/// (`bearing_boss.rs`), or full `type_id` (`cadio.dsl/bearing_boss`).
pub fn find_bundled_dsl_source(slug_or_type_id: &str) -> Option<(&'static str, &'static str)> {
    let trimmed = slug_or_type_id.trim();
    let short = trimmed
        .strip_prefix("cadio.dsl/")
        .unwrap_or(trimmed)
        .strip_suffix(".rs")
        .unwrap_or_else(|| trimmed.strip_prefix("cadio.dsl/").unwrap_or(trimmed));
    BUNDLED_DSL_PACKAGES
        .iter()
        .find(|(file_name, _)| file_name.strip_suffix(".rs") == Some(short))
        .copied()
}

/// Lazily decompressed & compiled bundled `.wasm` plugin so cold `Session::new()` / browser boot
/// pays zero DEFLATE and zero `wasmi` compilation cost until a user actually applies
/// `cadio.wasm/finned_heatsink`.
#[derive(Debug)]
struct LazyBundledWasm {
    schema: PackageSchema,
    sha256: String,
    limits: WasmSandboxLimits,
    deflated_bytes: &'static [u8],
    compiled: OnceLock<Arc<CompiledWasmPlugin>>,
}

impl LazyBundledWasm {
    fn get_or_compile(&self) -> Result<&Arc<CompiledWasmPlugin>, PluginError> {
        if let Some(plugin) = self.compiled.get() {
            return Ok(plugin);
        }
        use std::io::Read as _;
        let mut decoder = flate2::read::DeflateDecoder::new(self.deflated_bytes);
        let mut raw = Vec::with_capacity(512 * 1024);
        decoder.read_to_end(&mut raw).map_err(|err| {
            PluginError::InvalidWasmModule(format!(
                "failed to decompress bundled Wasm plugin: {err}"
            ))
        })?;
        let _ = verify_sha256(&raw, &self.sha256)?;
        let compiled = Arc::new(CompiledWasmPlugin::from_bytes(&raw, self.limits)?);
        let _ = self.compiled.set(compiled);
        self.compiled.get().ok_or_else(|| {
            PluginError::InvalidWasmModule("failed to initialize bundled Wasm plugin".to_owned())
        })
    }
}

static DEFAULT_DSL_PACKAGES: LazyLock<Vec<Arc<DslFeaturePackage>>> = LazyLock::new(|| {
    BUNDLED_DSL_PACKAGES
        .iter()
        .map(|(file_name, source)| {
            Arc::new(
                DslFeaturePackage::from_bundled_source(source).unwrap_or_else(|err| {
                    panic!("embedded {file_name} package invalid: {err}");
                }),
            )
        })
        .collect()
});

static DEFAULT_WASM_HEATSINK: LazyLock<Arc<LazyBundledWasm>> = LazyLock::new(|| {
    let schema: PackageSchema = serde_json::from_str(BUNDLED_WASM_HEATSINK_SCHEMA_JSON)
        .unwrap_or_else(|err| panic!("embedded finned_heatsink schema JSON invalid: {err}"));
    schema
        .validate()
        .unwrap_or_else(|err| panic!("embedded finned_heatsink schema invalid: {err}"));
    Arc::new(LazyBundledWasm {
        schema,
        sha256: BUNDLED_WASM_HEATSINK_SHA256.to_owned(),
        limits: WasmSandboxLimits::default(),
        deflated_bytes: EMBEDDED_FINNED_HEATSINK_WASM_DEFLATE,
        compiled: OnceLock::new(),
    })
});

#[derive(Clone, Debug)]
enum RegisteredPackage {
    Dsl(Arc<DslFeaturePackage>),
    Wasm(Arc<CompiledWasmPlugin>),
    LazyWasm(Arc<LazyBundledWasm>),
}

impl RegisteredPackage {
    fn schema(&self) -> &PackageSchema {
        match self {
            Self::Dsl(pkg) => &pkg.schema,
            Self::Wasm(wasm) => &wasm.schema,
            Self::LazyWasm(wasm) => &wasm.schema,
        }
    }

    fn runtime(&self) -> PackageRuntime {
        match self {
            Self::Dsl(_) => PackageRuntime::Dsl,
            Self::Wasm(_) | Self::LazyWasm(_) => PackageRuntime::Wasm,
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
            Self::LazyWasm(wasm) => CustomFeaturePackageInfo {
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
    #[cfg(not(target_arch = "wasm32"))]
    load_policy: PackageLoadPolicy,
}

impl CustomFeaturePluginHost {
    /// Empty host with zero packages registered (useful for portable-replay testing).
    pub fn empty() -> Self {
        Self::default()
    }

    /// Host pre-populated with Cadio's official open-source `.rs` DSL library (`cadio.dsl/*`,
    /// 21 electromechanical packages) and lazily compiled reference `.wasm` compute
    /// (`finned_heatsink`) package via cheap process-wide `LazyLock` clones.
    pub fn with_defaults() -> Self {
        let mut host = Self::default();
        for pkg in DEFAULT_DSL_PACKAGES.iter() {
            let dsl = Arc::clone(pkg);
            host.packages
                .insert(dsl.schema.type_id.clone(), RegisteredPackage::Dsl(dsl));
        }
        let wasm = Arc::clone(&DEFAULT_WASM_HEATSINK);
        host.packages.insert(
            wasm.schema.type_id.clone(),
            RegisteredPackage::LazyWasm(wasm),
        );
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

    /// Verify a mandatory SHA-256 pin against `source`, then validate and register the `.rs` package.
    pub fn register_dsl_source_pinned(
        &mut self,
        source: &str,
        expected_sha256: &str,
    ) -> Result<CustomFeaturePackageInfo, PluginError> {
        let _ = verify_sha256(source.as_bytes(), expected_sha256)?;
        self.register_dsl_source(source)
    }

    /// Fetch, SHA-256-verify, validate, and register an external `.rs` custom feature package from
    /// a local file/directory, pinned Git repo, or HTTPS URL.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_pinned_package(
        &mut self,
        source: &PackageSource,
        policy: &PackageLoadPolicy,
    ) -> Result<CustomFeaturePackageInfo, PluginError> {
        let loaded = fetch_pinned_dsl_source(source, policy)?;
        self.register_dsl_source(&loaded.source)
    }

    /// Return the active external package fetch policy (production defaults forbid `file://` Git
    /// repos and plaintext loopback HTTP).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_policy(&self) -> &PackageLoadPolicy {
        &self.load_policy
    }

    /// Override the external package fetch policy (e.g. for offline bare-git / loopback-HTTP tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_load_policy(&mut self, policy: PackageLoadPolicy) {
        self.load_policy = policy;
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
            RegisteredPackage::LazyWasm(wasm) => {
                let compiled = wasm.get_or_compile()?;
                compiled.lower(instance_id, &validated)?
            }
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
