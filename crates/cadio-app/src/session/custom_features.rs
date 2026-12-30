//! Custom feature application, parameter re-evaluation, suppression, and unified package host
//! wiring (`.rs` DSL packages + optional `.wasm` compute modules + built-in Rust features)
//! on [`Session`].

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    CustomFeatureInstance, CustomFeatureParamKind, CustomFeatureSchema, Record, Unit,
    is_valid_custom_feature_id,
};
use serde_json::Value;

use crate::plugins::{
    CustomFeaturePackageInfo, CustomFeaturePluginHost, PackageRuntime, PluginError,
    WasmSandboxLimits,
};

use super::program::{ReplayLocation, replay_editable, save};
use super::{Registry, Session};

const TEMP_PART: &str = "__cadio_cf__";
const TEMP_PREFIX: &str = "__cadio_cf__/";

impl Session {
    /// Custom feature instances persisted on the active document.
    pub fn custom_features(&self) -> &[CustomFeatureInstance] {
        &self.document.custom_features
    }

    /// Replace the document's custom feature metadata (used during replay/load).
    pub(super) fn set_custom_features(&mut self, instances: Vec<CustomFeatureInstance>) {
        self.document.custom_features = instances;
    }

    /// Read-only access to the session's compiled-in custom feature registry.
    pub fn custom_feature_registry(&self) -> &cadio_design::CustomFeatureRegistry {
        &self.custom_feature_registry
    }

    /// Mutable access so callers or tests can register additional Rust custom features.
    pub fn custom_feature_registry_mut(&mut self) -> &mut cadio_design::CustomFeatureRegistry {
        &mut self.custom_feature_registry
    }

    /// Read-only access to the unified `.rs` DSL + `.wasm` custom feature package host.
    pub fn custom_feature_plugin_host(&self) -> &CustomFeaturePluginHost {
        &self.plugin_host
    }

    /// Mutable access to the unified `.rs` DSL + `.wasm` custom feature package host.
    pub fn custom_feature_plugin_host_mut(&mut self) -> &mut CustomFeaturePluginHost {
        &mut self.plugin_host
    }

    /// Register an open-source `.rs` DSL custom feature package from source text.
    pub fn register_custom_feature_dsl(
        &mut self,
        source: &str,
    ) -> Result<CustomFeaturePackageInfo, PluginError> {
        self.plugin_host.register_dsl_source(source)
    }

    /// Register a zero-import sandboxed `.wasm` custom feature compute module from bytes.
    pub fn register_custom_feature_wasm(
        &mut self,
        wasm_bytes: &[u8],
        limits: WasmSandboxLimits,
    ) -> Result<CustomFeaturePackageInfo, PluginError> {
        self.plugin_host.register_wasm_bytes(wasm_bytes, limits)
    }

    /// Look up the [`CustomFeatureSchema`] for `type_id` across `.rs` DSL, `.wasm`, and built-ins.
    pub fn custom_feature_schema(&self, type_id: &str) -> Option<CustomFeatureSchema> {
        self.plugin_host.schema(type_id).or_else(|| {
            self.custom_feature_registry
                .get(type_id)
                .map(|f| f.schema())
        })
    }

    /// Look up the execution backend (`Dsl`, `Wasm`, or `Builtin`) for `type_id`.
    pub fn custom_feature_runtime(&self, type_id: &str) -> Option<PackageRuntime> {
        self.plugin_host.runtime_of(type_id).or_else(|| {
            self.custom_feature_registry
                .get(type_id)
                .map(|_| PackageRuntime::Builtin)
        })
    }

    /// Look up an explicit unit string declared by a `.rs` DSL or `.wasm` package for a parameter.
    pub fn custom_feature_param_unit(&self, type_id: &str, param_name: &str) -> Option<String> {
        self.plugin_host.param_unit(type_id, param_name)
    }

    /// Schemas of all registered custom features (`.rs` DSL, `.wasm`, and built-ins) in
    /// deterministic `type_id` order.
    pub fn list_custom_feature_schemas(&self) -> Vec<CustomFeatureSchema> {
        let mut by_id: BTreeMap<String, CustomFeatureSchema> = BTreeMap::new();
        for schema in self.custom_feature_registry.schemas() {
            by_id.insert(schema.type_id.clone(), schema);
        }
        for schema in self.plugin_host.schemas() {
            by_id.insert(schema.type_id.clone(), schema);
        }
        by_id.into_values().collect()
    }

    /// Package summaries for all registered custom features (`.rs` DSL, `.wasm`, and built-ins)
    /// in deterministic `type_id` order.
    pub fn list_custom_feature_packages(&self) -> Vec<CustomFeaturePackageInfo> {
        let mut by_id: BTreeMap<String, CustomFeaturePackageInfo> = BTreeMap::new();
        for schema in self.custom_feature_registry.schemas() {
            let units = schema
                .params
                .iter()
                .map(|p| {
                    let u = match p.kind {
                        CustomFeatureParamKind::Length => "mm".to_owned(),
                        CustomFeatureParamKind::Angle => "deg".to_owned(),
                        _ => String::new(),
                    };
                    (p.name.clone(), u)
                })
                .collect();
            by_id.insert(
                schema.type_id.clone(),
                CustomFeaturePackageInfo {
                    type_id: schema.type_id,
                    version: schema.version,
                    display_name: schema.display_name,
                    category: schema.category,
                    runtime: PackageRuntime::Builtin,
                    sha256: String::new(),
                    units,
                    limits: None,
                    source: None,
                },
            );
        }
        for info in self.plugin_host.package_infos() {
            by_id.insert(info.type_id.clone(), info);
        }
        by_id.into_values().collect()
    }

    /// Look up a custom feature instance by its id.
    pub fn custom_feature_by_id(&self, id: &str) -> Option<&CustomFeatureInstance> {
        self.document
            .custom_features
            .iter()
            .find(|inst| inst.id == id)
    }

    /// Return the custom feature instance that owns `record_id`, if any.
    pub fn custom_feature_owner(&self, record_id: &str) -> Option<&CustomFeatureInstance> {
        self.document
            .custom_features
            .iter()
            .find(|inst| inst.member_records.iter().any(|m| m == record_id))
    }

    /// Return the primary active (non-suppressed) solid output feature id for `instance_id`,
    /// falling back to the last member feature id when all members are suppressed.
    pub fn custom_feature_primary_output(&self, instance_id: &str) -> Option<String> {
        let inst = self.custom_feature_by_id(instance_id)?;
        let active = inst.member_records.iter().rev().find(|member| {
            self.document_feature(member)
                .is_some_and(|f| f.body.is_some() && !f.suppressed)
        });
        active.cloned().or_else(|| {
            inst.member_records
                .iter()
                .rev()
                .find(|member| self.document_feature(member).is_some())
                .cloned()
        })
    }

    fn next_custom_feature_id(&self) -> String {
        let mut idx = 1usize;
        loop {
            let candidate = format!("cf_{idx}");
            let used = self
                .document
                .custom_features
                .iter()
                .any(|c| c.id == candidate)
                || self.features().iter().any(|f| f.id == candidate);
            if !used {
                return candidate;
            }
            idx += 1;
        }
    }

    fn lower_any_custom_feature(
        &self,
        type_id: &str,
        instance_id: &str,
        params: &Value,
    ) -> Result<(CustomFeatureInstance, Vec<Record>), String> {
        if !is_valid_custom_feature_id(instance_id) {
            return Err(format!("invalid custom feature id `{instance_id}`"));
        }
        if self.plugin_host.contains(type_id) {
            self.plugin_host
                .lower(type_id, instance_id, params)
                .map_err(|err| err.to_string())
        } else {
            lower_custom_feature(&self.custom_feature_registry, type_id, instance_id, params)
        }
    }

    /// Lower a registered custom feature into atomic records and apply it atomically.
    pub fn apply_custom_feature(
        &mut self,
        registry: &Registry,
        type_id: &str,
        instance_id: Option<&str>,
        params: Value,
    ) -> Result<CustomFeatureInstance, String> {
        let id = match instance_id {
            Some(raw) if !raw.trim().is_empty() => raw.trim().to_owned(),
            _ => self.next_custom_feature_id(),
        };
        if self.custom_feature_by_id(&id).is_some() {
            return Err(format!("custom feature id `{id}` already exists"));
        }

        let (instance, lowered_records) = self.lower_any_custom_feature(type_id, &id, &params)?;

        let mut doc = save(self);
        for rec in lowered_records {
            doc.push(rec);
        }
        doc.custom_features.push(instance.clone());

        let replayed = replay_editable(registry, &doc, ReplayLocation::of(self))
            .map_err(|err| err.to_string())?;
        self.replace_with(replayed);
        Ok(instance)
    }

    /// Update a custom feature's parameters and regenerate its lowered records in place.
    pub fn edit_custom_feature(
        &mut self,
        registry: &Registry,
        instance_id: &str,
        params_patch: Value,
    ) -> Result<CustomFeatureInstance, String> {
        let existing = self
            .custom_feature_by_id(instance_id)
            .ok_or_else(|| format!("unknown custom feature instance `{instance_id}`"))?
            .clone();

        let was_selected_member = self
            .selected_feature_id()
            .is_some_and(|sel| existing.member_records.iter().any(|m| m == sel));

        let mut merged = serde_json::Map::new();
        for (k, v) in &existing.params {
            merged.insert(k.clone(), v.clone());
        }
        match params_patch {
            Value::Object(patch) => {
                for (k, v) in patch {
                    merged.insert(k, v);
                }
            }
            Value::Null => {}
            _ => return Err("params must be a JSON object".to_owned()),
        }

        let (mut updated, mut new_records) =
            self.lower_any_custom_feature(&existing.type_id, instance_id, &Value::Object(merged))?;
        updated.suppressed = existing.suppressed;

        let new_primary = primary_solid_record_id(&new_records)
            .or_else(|| updated.member_records.last().cloned());

        let mut doc = save(self);
        let old_members: BTreeSet<&str> =
            existing.member_records.iter().map(String::as_str).collect();
        let old_program_records: Vec<&Record> = doc
            .program
            .iter()
            .filter(|r| old_members.contains(r.id.as_str()))
            .collect();
        let old_primary = primary_solid_record_id_refs(&old_program_records)
            .or_else(|| self.custom_feature_primary_output(instance_id));
        let insert_at = doc
            .program
            .iter()
            .position(|r| old_members.contains(r.id.as_str()))
            .unwrap_or(doc.program.len());
        doc.program.retain(|r| !old_members.contains(r.id.as_str()));

        // If a custom feature's primary output ID disappears or becomes a consumed operand across
        // parameter branches (e.g. a bool toggle adding/removing a trailing cut), remap downstream
        // program references AND other custom features' reference parameters to the new primary
        // output so both immediate replay and subsequent downstream custom-feature edits succeed.
        if let (Some(old_id), Some(new_id)) = (old_primary.as_deref(), new_primary.as_deref())
            && old_id != new_id
            && is_missing_or_consumed_in_records(&new_records, old_id)
        {
            for rec in doc.program.iter_mut().skip(insert_at) {
                replace_id_in_value(&mut rec.params, old_id, new_id);
                for ids in rec.resolved.values_mut() {
                    for id in ids.iter_mut() {
                        if id == old_id {
                            *id = new_id.to_owned();
                        }
                    }
                }
            }
            for cf in &mut doc.custom_features {
                if cf.id == instance_id {
                    continue;
                }
                for val in cf.params.values_mut() {
                    replace_id_in_value(val, old_id, new_id);
                }
            }
        }

        for (offset, rec) in new_records.drain(..).enumerate() {
            doc.program.insert(insert_at + offset, rec);
        }
        if let Some(slot) = doc.custom_features.iter_mut().find(|c| c.id == instance_id) {
            *slot = updated.clone();
        }

        let replayed = replay_editable(registry, &doc, ReplayLocation::of(self))
            .map_err(|err| err.to_string())?;
        self.replace_with(replayed);

        // Preserve selection on the regenerated custom feature output when the previously
        // selected member disappeared or became a boolean-consumed operand.
        if was_selected_member {
            let selection_ok = self.selected_feature_id().is_some_and(|sel| {
                updated.member_records.iter().any(|m| m == sel)
                    && self
                        .document_feature(sel)
                        .is_some_and(|f| !f.suppressed || updated.suppressed)
            });
            if !selection_ok
                && let Some(primary) = self.custom_feature_primary_output(instance_id)
                && let Some(pick) = self.pick_entity(&primary)
            {
                self.view_mut().selection_mut().hover(Some(pick));
                self.view_mut().selection_mut().click(false);
            }
        }
        Ok(updated)
    }

    /// Re-apply persisted custom-feature suppression flags after replaying atomic records.
    pub(super) fn apply_persisted_custom_feature_suppressions(&mut self) {
        let mut changed = false;
        for inst in &self.document.custom_features {
            if !inst.suppressed {
                continue;
            }
            for feature in &mut self.document.features {
                if inst.member_records.iter().any(|m| m == &feature.id) && !feature.suppressed {
                    feature.suppressed = true;
                    changed = true;
                }
            }
        }
        if changed {
            *self.scene_cache.borrow_mut() = None;
            *self.clash_cache.borrow_mut() = None;
            self.clash_eval = None;
        }
    }

    /// Suppress or unsuppress an entire custom feature instance and all its member records.
    pub fn set_custom_feature_suppressed(
        &mut self,
        registry: &Registry,
        instance_id: &str,
        suppressed: bool,
    ) -> Result<CustomFeatureInstance, String> {
        let Some(pos) = self
            .document
            .custom_features
            .iter()
            .position(|c| c.id == instance_id)
        else {
            return Err(format!("unknown custom feature instance `{instance_id}`"));
        };
        if self.document.custom_features[pos].suppressed == suppressed {
            return Ok(self.document.custom_features[pos].clone());
        }
        if suppressed {
            let members = self.document.custom_features[pos].member_records.clone();
            self.checkpoint();
            for feature in &mut self.document.features {
                if members.iter().any(|m| m == &feature.id) {
                    feature.suppressed = true;
                }
            }
            self.document.custom_features[pos].suppressed = true;
            *self.scene_cache.borrow_mut() = None;
            *self.clash_cache.borrow_mut() = None;
            self.clash_eval = None;
            Ok(self.document.custom_features[pos].clone())
        } else {
            // Replaying restores each member's true suppression state so boolean-consumed
            // tool bodies stay suppressed while only the active output solid returns.
            let mut doc = save(self);
            let Some(slot) = doc.custom_features.iter_mut().find(|c| c.id == instance_id) else {
                return Err(format!("unknown custom feature instance `{instance_id}`"));
            };
            slot.suppressed = false;
            let updated = slot.clone();
            let replayed = replay_editable(registry, &doc, ReplayLocation::of(self))
                .map_err(|err| err.to_string())?;
            self.replace_with(replayed);
            Ok(updated)
        }
    }
}

fn lower_custom_feature(
    registry: &cadio_design::CustomFeatureRegistry,
    type_id: &str,
    instance_id: &str,
    params: &Value,
) -> Result<(CustomFeatureInstance, Vec<Record>), String> {
    let (part_name, local_id, strip_temp) = match instance_id.split_once('/') {
        Some((part, local)) if !part.is_empty() && !local.is_empty() => (part, local, false),
        _ => (TEMP_PART, instance_id, true),
    };
    let part = cadio_design::Part::new(part_name);
    let built = registry
        .apply(type_id, local_id, params, part)
        .map_err(|err| err.to_string())?;
    let mut doc = built.program(Unit::Millimetre);
    let mut inst = doc
        .custom_features
        .pop()
        .ok_or_else(|| "custom feature produced no instance metadata".to_owned())?;
    if strip_temp {
        inst.id = strip_temp_prefix(&inst.id);
        inst.member_records = inst
            .member_records
            .into_iter()
            .map(|id| strip_temp_prefix(&id))
            .collect();
    }

    let records = doc
        .program
        .into_iter()
        .map(|mut rec| {
            if strip_temp {
                rec.id = strip_temp_prefix(&rec.id);
                strip_prefix_in_value(&mut rec.params);
                for ids in rec.resolved.values_mut() {
                    for id in ids.iter_mut() {
                        *id = strip_temp_prefix(id);
                    }
                }
            }
            rec.at = Some(cadio_model::SourceLocation::new(
                format!("custom:{type_id}"),
                1,
            ));
            rec
        })
        .collect();
    Ok((inst, records))
}

fn strip_temp_prefix(s: &str) -> String {
    s.strip_prefix(TEMP_PREFIX).unwrap_or(s).to_owned()
}

fn strip_prefix_in_value(value: &mut Value) {
    match value {
        Value::String(s) => {
            if let Some(stripped) = s.strip_prefix(TEMP_PREFIX) {
                *s = stripped.to_owned();
            }
        }
        Value::Array(items) => {
            for item in items {
                strip_prefix_in_value(item);
            }
        }
        Value::Object(map) => {
            for val in map.values_mut() {
                strip_prefix_in_value(val);
            }
        }
        _ => {}
    }
}

fn is_solid_creating_record(rec: &Record) -> bool {
    use cadio_model::commands;
    !rec.resolved.contains_key("target")
        && matches!(
            rec.command.as_str(),
            commands::CREATE_BODY
                | cadio_design::CREATE_CYLINDER
                | commands::CREATE_PROFILE
                | cadio_design::CREATE_SLOT
                | commands::TORUS
                | cadio_design::REVOLVE
                | commands::SWEEP
                | commands::LOFT
                | commands::EXTRUDE_TO_LIMIT
                | commands::BOOLEAN
                | commands::CUT
                | "doc.union"
                | "doc.subtract"
                | "doc.intersect"
                | commands::MIRROR
        )
}

fn primary_solid_record_id(records: &[Record]) -> Option<String> {
    records
        .iter()
        .rev()
        .find(|rec| is_solid_creating_record(rec))
        .map(|rec| rec.id.clone())
}

fn primary_solid_record_id_refs(records: &[&Record]) -> Option<String> {
    records
        .iter()
        .rev()
        .copied()
        .find(|rec| is_solid_creating_record(rec))
        .map(|rec| rec.id.clone())
}

fn is_missing_or_consumed_in_records(records: &[Record], id: &str) -> bool {
    use cadio_model::commands;
    if !records.iter().any(|r| r.id == id) {
        return true;
    }
    records.iter().any(|r| {
        matches!(
            r.command.as_str(),
            commands::BOOLEAN | commands::CUT | "doc.union" | "doc.subtract" | "doc.intersect"
        ) && (r.params.get("target").and_then(Value::as_str) == Some(id)
            || r.params.get("tool").and_then(Value::as_str) == Some(id)
            || r.params.get("a").and_then(Value::as_str) == Some(id)
            || r.params.get("b").and_then(Value::as_str) == Some(id))
    })
}

fn replace_id_in_value(value: &mut Value, from: &str, to: &str) {
    match value {
        Value::String(s) => {
            if s == from {
                *s = to.to_owned();
            }
        }
        Value::Array(items) => {
            for item in items {
                replace_id_in_value(item, from, to);
            }
        }
        Value::Object(map) => {
            for val in map.values_mut() {
                replace_id_in_value(val, from, to);
            }
        }
        _ => {}
    }
}
