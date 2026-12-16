//! Custom feature application, parameter re-evaluation, and suppression on [`Session`].

use std::collections::BTreeSet;

use cadio_model::{CustomFeatureInstance, CustomFeatureSchema, Record, Unit};
use serde_json::Value;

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

    /// Read-only access to the session's registered custom features.
    pub fn custom_feature_registry(&self) -> &cadio_design::CustomFeatureRegistry {
        &self.custom_feature_registry
    }

    /// Mutable access so callers or plugins can register additional custom features.
    pub fn custom_feature_registry_mut(&mut self) -> &mut cadio_design::CustomFeatureRegistry {
        &mut self.custom_feature_registry
    }

    /// Schemas of all registered custom features in deterministic `type_id` order.
    pub fn list_custom_feature_schemas(&self) -> Vec<CustomFeatureSchema> {
        self.custom_feature_registry.schemas()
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

        let (instance, lowered_records) =
            lower_custom_feature(&self.custom_feature_registry, type_id, &id, &params)?;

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

        let (mut updated, mut new_records) = lower_custom_feature(
            &self.custom_feature_registry,
            &existing.type_id,
            instance_id,
            &Value::Object(merged),
        )?;
        updated.suppressed = existing.suppressed;

        let mut doc = save(self);
        let old_members: BTreeSet<&str> =
            existing.member_records.iter().map(String::as_str).collect();
        let insert_at = doc
            .program
            .iter()
            .position(|r| old_members.contains(r.id.as_str()))
            .unwrap_or(doc.program.len());
        doc.program.retain(|r| !old_members.contains(r.id.as_str()));
        for (offset, rec) in new_records.drain(..).enumerate() {
            doc.program.insert(insert_at + offset, rec);
        }
        if let Some(slot) = doc.custom_features.iter_mut().find(|c| c.id == instance_id) {
            *slot = updated.clone();
        }

        let replayed = replay_editable(registry, &doc, ReplayLocation::of(self))
            .map_err(|err| err.to_string())?;
        self.replace_with(replayed);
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
