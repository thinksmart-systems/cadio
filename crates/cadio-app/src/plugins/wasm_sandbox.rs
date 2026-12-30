//! Optional sandboxed zero-import `.wasm` compute backend backed by pure-Rust `wasmi`.
//!
//! Enforces:
//! - zero host imports (no WASI, no ambient filesystem/network/clock/randomness),
//! - deterministic fuel/step budget executed in cooperative quanta,
//! - wall-clock timeout checked on every fuel quantum (works identically on native & `wasm32`),
//! - strict linear-memory ceiling (`StoreLimitsBuilder` + declared initial page check),
//! - bounded overflow-safe output payload decoding and closed-schema geometry recipe lowering.

use std::collections::BTreeMap;
use std::time::Duration;

use cadio_model::Record;
use serde_json::Value;
use wasmi::{
    Config, Engine, ExternType, Instance, Linker, Memory, Module, Store, StoreLimits,
    StoreLimitsBuilder, TrapCode, TypedFunc, TypedResumableCall, WasmParams, WasmResults,
};

use super::abi::{
    MAX_WASM_MODULE_BYTES, PackageSchema, PluginError, WASM_ABI_VERSION, WasmBuildRequest,
    WasmBuildResponse, WasmSandboxLimits, lower_wasm_recipe,
};
use super::dsl_package::sha256_hex;

/// Fuel slice per cooperative timeout check so infinite/slow loops trip wall-clock deadlines
/// promptly on both native desktop and `wasm32-unknown-unknown` with zero OS threads.
const FUEL_QUANTUM: u64 = 50_000;
/// WebAssembly linear memory page size in bytes (64 KiB).
const WASM_PAGE_BYTES: u64 = 65_536;

struct SandboxStoreState {
    limits: StoreLimits,
}

#[derive(Clone, Debug)]
struct ResolvedExports {
    abi_version: String,
    alloc: String,
    schema: String,
    build: String,
    output_ptr: String,
}

/// Validated, pre-compiled zero-import `.wasm` custom feature compute module.
#[derive(Clone)]
pub struct CompiledWasmPlugin {
    engine: Engine,
    module: Module,
    exports: ResolvedExports,
    pub schema: PackageSchema,
    pub limits: WasmSandboxLimits,
    pub sha256: String,
}

impl std::fmt::Debug for CompiledWasmPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompiledWasmPlugin")
            .field("type_id", &self.schema.type_id)
            .field("version", &self.schema.version)
            .field("sha256", &self.sha256)
            .field("limits", &self.limits)
            .finish()
    }
}

impl CompiledWasmPlugin {
    /// Compile, audit imports & memory bounds, verify ABI version, and load/validate schema
    /// from raw `.wasm` binary bytes.
    pub fn from_bytes(wasm_bytes: &[u8], limits: WasmSandboxLimits) -> Result<Self, PluginError> {
        if wasm_bytes.len() > MAX_WASM_MODULE_BYTES {
            return Err(PluginError::ModuleTooLarge {
                actual: wasm_bytes.len(),
                limit: MAX_WASM_MODULE_BYTES,
            });
        }

        let mut config = Config::default();
        config.consume_fuel(true);
        config.allow_start_fn(false);
        let engine = Engine::new(&config);

        let module = Module::new(&engine, wasm_bytes)
            .map_err(|err| PluginError::InvalidWasmModule(err.to_string()))?;

        // 1. Strict zero-import audit: refuse any WASI or host import immediately.
        if let Some(imp) = module.imports().next() {
            return Err(PluginError::DisallowedImport {
                module: imp.module().to_owned(),
                name: imp.name().to_owned(),
            });
        }

        // 2. Inspect declared linear memory export & upfront initial size against memory cap.
        let mut saw_memory = false;
        let mut export_names = Vec::new();
        for exp in module.exports() {
            export_names.push(exp.name().to_owned());
            if exp.name() == "memory"
                && let ExternType::Memory(mem_ty) = exp.ty()
            {
                saw_memory = true;
                let min_bytes = mem_ty.minimum().saturating_mul(WASM_PAGE_BYTES);
                if min_bytes > limits.max_memory_bytes as u64 {
                    return Err(PluginError::MemoryLimitExceeded {
                        limit_bytes: limits.max_memory_bytes,
                    });
                }
            }
        }
        if !saw_memory {
            return Err(PluginError::MissingExport("memory".to_owned()));
        }

        // 3. Resolve required ABI function exports (exact name preferred, unique mangled fallback).
        let exports = ResolvedExports {
            abi_version: resolve_export(&export_names, "cadio_cf_abi_version")?,
            alloc: resolve_export(&export_names, "cadio_cf_alloc")?,
            schema: resolve_export(&export_names, "cadio_cf_schema")?,
            build: resolve_export(&export_names, "cadio_cf_build")?,
            output_ptr: resolve_export(&export_names, "cadio_cf_output_ptr")?,
        };

        // 4. Probe ABI version and decode/validate schema in a fresh sandboxed store.
        let (mut store, instance, memory) = instantiate_fresh(&engine, &module, limits)?;
        let mut budget = CallBudget::new(limits);

        let abi_fn = instance
            .get_typed_func::<(), i32>(&store, &exports.abi_version)
            .map_err(|err| {
                PluginError::MissingExport(format!("cadio_cf_abi_version signature: {err}"))
            })?;
        let abi_ver = call_bounded(&mut store, &abi_fn, (), &mut budget)?;
        if abi_ver != WASM_ABI_VERSION as i32 {
            return Err(PluginError::UnsupportedAbiVersion {
                found: abi_ver,
                expected: WASM_ABI_VERSION,
            });
        }

        let schema_fn = instance
            .get_typed_func::<(), i32>(&store, &exports.schema)
            .map_err(|err| {
                PluginError::MissingExport(format!("cadio_cf_schema signature: {err}"))
            })?;
        let out_ptr_fn = instance
            .get_typed_func::<(), i32>(&store, &exports.output_ptr)
            .map_err(|err| {
                PluginError::MissingExport(format!("cadio_cf_output_ptr signature: {err}"))
            })?;

        let schema_len = call_bounded(&mut store, &schema_fn, (), &mut budget)?;
        let schema_ptr = call_bounded(&mut store, &out_ptr_fn, (), &mut budget)?;
        let schema_bytes = read_guest_output(&store, &memory, schema_ptr, schema_len, limits)?;
        let schema: PackageSchema = serde_json::from_slice(schema_bytes).map_err(|err| {
            PluginError::MalformedOutput(format!("schema JSON decode failed: {err}"))
        })?;
        schema.validate()?;

        Ok(Self {
            engine,
            module,
            exports,
            schema,
            limits,
            sha256: sha256_hex(wasm_bytes),
        })
    }

    /// Execute `cadio_cf_build` inside a fresh isolated `wasmi::Store` and lower the validated
    /// geometry recipe into scoped [`Record`] entries.
    pub fn lower(
        &self,
        instance_id: &str,
        params: &BTreeMap<String, Value>,
    ) -> Result<Vec<Record>, PluginError> {
        let request = WasmBuildRequest {
            abi_version: WASM_ABI_VERSION,
            instance_id,
            unit: "mm",
            params,
        };
        let req_bytes = serde_json::to_vec(&request)
            .map_err(|err| PluginError::MalformedOutput(err.to_string()))?;

        let (mut store, instance, memory) =
            instantiate_fresh(&self.engine, &self.module, self.limits)?;
        let mut budget = CallBudget::new(self.limits);

        let alloc_fn = instance
            .get_typed_func::<i32, i32>(&store, &self.exports.alloc)
            .map_err(|err| PluginError::MissingExport(format!("cadio_cf_alloc: {err}")))?;
        let build_fn = instance
            .get_typed_func::<(i32, i32), i32>(&store, &self.exports.build)
            .map_err(|err| PluginError::MissingExport(format!("cadio_cf_build: {err}")))?;
        let out_ptr_fn = instance
            .get_typed_func::<(), i32>(&store, &self.exports.output_ptr)
            .map_err(|err| PluginError::MissingExport(format!("cadio_cf_output_ptr: {err}")))?;

        let req_len_i32 = i32::try_from(req_bytes.len()).map_err(|_| {
            PluginError::MalformedOutput("request payload exceeds i32 length".to_owned())
        })?;
        let input_ptr = call_bounded(&mut store, &alloc_fn, req_len_i32, &mut budget)?;
        let input_off = usize::try_from(input_ptr).map_err(|_| {
            PluginError::MalformedOutput(format!("negative guest input pointer {input_ptr}"))
        })?;
        let input_end = input_off.checked_add(req_bytes.len()).ok_or_else(|| {
            PluginError::MalformedOutput("guest input buffer range overflow".to_owned())
        })?;
        {
            let mem = memory.data_mut(&mut store);
            let Some(dst) = mem.get_mut(input_off..input_end) else {
                return Err(PluginError::MemoryLimitExceeded {
                    limit_bytes: self.limits.max_memory_bytes,
                });
            };
            dst.copy_from_slice(&req_bytes);
        }

        let out_len = call_bounded(&mut store, &build_fn, (input_ptr, req_len_i32), &mut budget)?;
        let out_ptr = call_bounded(&mut store, &out_ptr_fn, (), &mut budget)?;
        let out_bytes = read_guest_output(&store, &memory, out_ptr, out_len, self.limits)?;
        let response: WasmBuildResponse = serde_json::from_slice(out_bytes).map_err(|err| {
            PluginError::MalformedOutput(format!("build response JSON decode failed: {err}"))
        })?;

        lower_wasm_recipe(&self.schema.type_id, instance_id, response)
    }
}

struct CallBudget {
    limits: WasmSandboxLimits,
    remaining_fuel: u64,
    started: crate::time::Instant,
}

impl CallBudget {
    fn new(limits: WasmSandboxLimits) -> Self {
        Self {
            limits,
            remaining_fuel: limits.max_fuel,
            started: crate::time::Instant::now(),
        }
    }

    fn check_timeout(&self) -> Result<(), PluginError> {
        if self.started.elapsed() >= Duration::from_millis(self.limits.timeout_ms) {
            return Err(PluginError::TimeoutExceeded {
                limit_ms: self.limits.timeout_ms,
            });
        }
        Ok(())
    }
}

fn instantiate_fresh(
    engine: &Engine,
    module: &Module,
    limits: WasmSandboxLimits,
) -> Result<(Store<SandboxStoreState>, Instance, Memory), PluginError> {
    let store_limits = StoreLimitsBuilder::new()
        .memory_size(limits.max_memory_bytes)
        .table_elements(1024)
        .instances(1)
        .tables(2)
        .memories(1)
        .build();
    let mut store = Store::new(
        engine,
        SandboxStoreState {
            limits: store_limits,
        },
    );
    store.limiter(|state| &mut state.limits);
    store
        .set_fuel(limits.max_fuel)
        .map_err(|err| PluginError::InvalidWasmModule(err.to_string()))?;

    let linker = Linker::<SandboxStoreState>::new(engine);
    let instance = linker
        .instantiate_and_start(&mut store, module)
        .map_err(|err| map_wasmi_error(&err, limits))?;
    let memory = instance
        .get_memory(&store, "memory")
        .ok_or_else(|| PluginError::MissingExport("memory".to_owned()))?;
    if memory.data(&store).len() > limits.max_memory_bytes {
        return Err(PluginError::MemoryLimitExceeded {
            limit_bytes: limits.max_memory_bytes,
        });
    }
    Ok((store, instance, memory))
}

fn call_bounded<Params, Results>(
    store: &mut Store<SandboxStoreState>,
    func: &TypedFunc<Params, Results>,
    params: Params,
    budget: &mut CallBudget,
) -> Result<Results, PluginError>
where
    Params: WasmParams,
    Results: WasmResults,
{
    budget.check_timeout()?;
    let slice = budget.remaining_fuel.min(FUEL_QUANTUM);
    if slice == 0 {
        return Err(PluginError::FuelExhausted {
            limit: budget.limits.max_fuel,
        });
    }
    budget.remaining_fuel -= slice;
    store
        .set_fuel(slice)
        .map_err(|err| map_wasmi_error(&err, budget.limits))?;

    let mut state = func
        .call_resumable(&mut *store, params)
        .map_err(|err| map_wasmi_error(&err, budget.limits))?;

    loop {
        match state {
            TypedResumableCall::Finished(res) => {
                let leftover = store.get_fuel().unwrap_or(0);
                budget.remaining_fuel = budget.remaining_fuel.saturating_add(leftover);
                budget.check_timeout()?;
                return Ok(res);
            }
            TypedResumableCall::OutOfFuel(handle) => {
                budget.check_timeout()?;
                let next_slice = budget.remaining_fuel.min(FUEL_QUANTUM);
                if next_slice == 0 {
                    return Err(PluginError::FuelExhausted {
                        limit: budget.limits.max_fuel,
                    });
                }
                budget.remaining_fuel -= next_slice;
                store
                    .set_fuel(next_slice)
                    .map_err(|err| map_wasmi_error(&err, budget.limits))?;
                state = handle
                    .resume(&mut *store)
                    .map_err(|err| map_wasmi_error(&err, budget.limits))?;
            }
            TypedResumableCall::HostTrap(_) => {
                return Err(PluginError::Trap("unexpected host trap".to_owned()));
            }
        }
    }
}

fn read_guest_output<'a>(
    store: &'a Store<SandboxStoreState>,
    memory: &Memory,
    ptr: i32,
    len: i32,
    limits: WasmSandboxLimits,
) -> Result<&'a [u8], PluginError> {
    let off = usize::try_from(ptr)
        .map_err(|_| PluginError::MalformedOutput(format!("negative output pointer {ptr}")))?;
    let byte_len = usize::try_from(len)
        .map_err(|_| PluginError::MalformedOutput(format!("negative output length {len}")))?;
    if byte_len == 0 {
        return Err(PluginError::MalformedOutput(
            "plugin returned empty output payload".to_owned(),
        ));
    }
    if byte_len > limits.max_output_bytes {
        return Err(PluginError::OutputLimitExceeded {
            actual: byte_len,
            limit: limits.max_output_bytes,
        });
    }
    let end = off
        .checked_add(byte_len)
        .ok_or_else(|| PluginError::MalformedOutput("output pointer overflow".to_owned()))?;
    let mem = memory.data(store);
    mem.get(off..end).ok_or_else(|| {
        PluginError::MalformedOutput(format!(
            "output slice {off}..{end} exceeds guest linear memory ({} bytes)",
            mem.len()
        ))
    })
}

fn resolve_export(names: &[String], expected: &str) -> Result<String, PluginError> {
    if let Some(exact) = names.iter().find(|name| name.as_str() == expected) {
        return Ok(exact.clone());
    }
    // Pure-safe-Rust `wasm32-unknown-unknown` builds compiled with `-C link-arg=--export-all`
    // emit v0 mangled symbols ending with `<len><expected>` (e.g. `_RNvCs...14cadio_cf_alloc`).
    let suffix = format!("{}{}", expected.len(), expected);
    let mut matches: Vec<&String> = names
        .iter()
        .filter(|name| name.ends_with(&suffix))
        .collect();
    matches.sort_by_key(|name| name.len());
    if let Some(best) = matches.first()
        && matches.len() == 1
    {
        return Ok((*best).clone());
    }
    Err(PluginError::MissingExport(expected.to_owned()))
}

fn map_wasmi_error(err: &wasmi::Error, limits: WasmSandboxLimits) -> PluginError {
    if let Some(trap) = err.as_trap_code() {
        return match trap {
            TrapCode::OutOfFuel => PluginError::FuelExhausted {
                limit: limits.max_fuel,
            },
            TrapCode::MemoryOutOfBounds => PluginError::MemoryLimitExceeded {
                limit_bytes: limits.max_memory_bytes,
            },
            other => PluginError::Trap(format!("{other:?}")),
        };
    }
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("fuel") {
        PluginError::FuelExhausted {
            limit: limits.max_fuel,
        }
    } else if lower.contains("memory") && (lower.contains("limit") || lower.contains("grow")) {
        PluginError::MemoryLimitExceeded {
            limit_bytes: limits.max_memory_bytes,
        }
    } else {
        PluginError::Trap(msg)
    }
}
