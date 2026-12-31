//! Use the same feature name for a placed body and for its definition.
use super::*;

impl<'a> LiftContext<'a> {
    pub(super) fn get(&self, record_id: &str, field_path: &str) -> Option<&'a str> {
        self.bindings_by_record
            .get(record_id)
            .and_then(|fields| fields.get(field_path).copied())
    }

    pub(super) fn has(&self, record_id: &str, field_path: &str) -> bool {
        self.get(record_id, field_path).is_some()
    }

    pub(super) fn choose_ids(
        &mut self,
        part_name: &str,
        items: &[(usize, &Record, String)],
    ) -> BTreeMap<usize, String> {
        // Choose stable, collision-free Rust feature IDs, preferring the created entity ID
        // (e.g. `f1`, `f2`) for creation commands so downstream targets match directly.
        let mut used_ids = BTreeSet::new();
        let mut chosen_ids: BTreeMap<usize, String> = BTreeMap::new();
        for &(record_index, record, ref raw_feat_id) in items {
            let is_creator = matches!(
                record.command.as_str(),
                OCCURRENCE
                    | CREATE_BODY
                    | CREATE_PROFILE
                    | CREATE_CYLINDER
                    | CREATE_SLOT
                    | TORUS
                    | CREATE_COIL_SPRING
                    | REVOLVE
                    | BOOLEAN
                    | CUT
                    | SHELL
                    | MIRROR
                    | DATUM_PLANE
                    | DATUM_AXIS
                    | SWEEP
                    | LOFT
                    | cadio_model::commands::MOLD_SHRINKAGE
                    | cadio_model::commands::CREATE_PIPE_ROUTE
                    | cadio_model::commands::CREATE_WIRE_HARNESS
                    | cadio_model::commands::ADD_ROUTING_FITTING
            );
            if record.command == cadio_model::commands::MOLD_SPLIT {
                let created_pair = match record.resolved.get("created").map(Vec::as_slice) {
                    Some([c, v]) => Some((c.as_str(), v.as_str())),
                    _ => None,
                };
                for (param_key, fallback) in [
                    ("core_id", created_pair.map(|(c, _)| c)),
                    ("cavity_id", created_pair.map(|(_, v)| v)),
                ] {
                    if let Some(raw) = record
                        .params
                        .get(param_key)
                        .and_then(serde_json::Value::as_str)
                        .or(fallback)
                    {
                        let local = strip_part_prefix(part_name, raw);
                        if !local.is_empty() && !local.contains('/') {
                            used_ids.insert(local.to_owned());
                            self.bind_entity(raw, format!("{part_name}/{local}"));
                        }
                    }
                }
            }
            let created = match record.resolved.get("created").map(Vec::as_slice) {
                Some([entity]) if is_creator => Some(entity),
                _ => None,
            };
            let preferred = created
                .map(|entity| strip_part_prefix(part_name, entity))
                .filter(|name| !name.is_empty() && !name.contains('/') && !used_ids.contains(*name))
                .unwrap_or(raw_feat_id);
            let final_id = unique_feature_id(preferred, &mut used_ids);
            if let Some(entity) = created {
                self.bind_entity(entity, format!("{part_name}/{final_id}"));
            }
            chosen_ids.insert(record_index, final_id);
        }

        chosen_ids
    }

    fn bind_entity(&mut self, entity: &str, qualified: String) {
        self.definitions
            .entry(entity.to_owned())
            .and_modify(|reference| *reference = None)
            .or_insert(Some(qualified));
    }

    /// The flat assembly owns these placements, so their references use
    /// leaf names, unlike occurrences kept inside the part history.
    pub(super) fn bind_placements(
        &mut self,
        assembly: &str,
        records: &[(usize, &Record)],
    ) -> Result<(), String> {
        let mut names = crate::assembly::LeafNames::default();
        for &(_, record) in records {
            let count = match record.command.as_str() {
                OCCURRENCE => 1,
                PATTERN_LINEAR | PATTERN_CIRCULAR => {
                    cadio_model::commands::validate_record(&record.command, &record.params)?;
                    record.params["count"]
                        .as_u64()
                        .ok_or_else(|| "pattern missing integer count".to_owned())?
                        as usize
                }
                _ => continue,
            };
            let Some(definition) = record.params["definition"].as_str() else {
                continue;
            };
            let mut ids = names.reserve(assembly, self.definition(definition)?, count);
            if let Some(created) = record.resolved.get("created") {
                if created.len() != count {
                    return Err(format!("placement count mismatch for {}", record.id));
                }
                for (entity, id) in created.iter().zip(ids) {
                    self.bind_entity(entity, id);
                }
            } else if record.command == OCCURRENCE
                && let Some(id) = ids.next()
            {
                self.bind_entity(&record.id, id);
            }
        }
        Ok(())
    }

    pub(super) fn placed_mate(&self, record: &Record) -> Result<MateParams, String> {
        let mut mate: MateParams = serde_json::from_value(record.params.clone())
            .map_err(|e| format!("invalid {MATE} params: {e}"))?;
        for anchor in [&mut mate.parent, &mut mate.child] {
            anchor.entity = self.definition(&anchor.entity)?.to_owned();
        }
        Ok(mate)
    }

    pub(super) fn definition<'b>(&'b self, name: &'b str) -> Result<&'b str, String> {
        match self.definitions.get(name) {
            Some(Some(qualified)) => Ok(qualified),
            Some(None) => Err(format!("more than one part defines `{name}`")),
            None => Ok(name),
        }
    }
}

/// Placed and projected instances have an identity in the feature history. Moving them to
/// the final assembly would rename them and build them after their consumers.
pub(super) fn local_sources(document: &Document) -> BTreeSet<&str> {
    let mut sources: BTreeSet<_> = document
        .program
        .iter()
        .filter(|record| record.command == CREATE_PROFILE)
        .filter_map(|record| record.params.get("projections")?.as_array())
        .flatten()
        .filter_map(|link| link.get("entity")?.as_str())
        .collect();
    sources.extend(
        document
            .program
            .iter()
            .filter_map(|r| r.resolved.get("beside")?.first().map(String::as_str)),
    );
    // An in-place move needs the instance before the assembly is emitted.
    sources.extend(
        document
            .program
            .iter()
            .filter(|r| r.command == PLACE)
            .filter_map(|r| r.params["id"].as_str()),
    );
    // The mate solver owns these placements. A standalone part cannot
    // project from a solved pose until it can evaluate the entire assembly.
    for mate in document.program.iter().filter(|r| r.command == MATE) {
        for end in ["parent", "child"] {
            if let Some(entity) = mate.params[end]["entity"].as_str() {
                sources.remove(entity);
            }
        }
    }
    sources
}

pub(super) fn is_assembly_record(record: &Record, projected: &BTreeSet<&str>) -> bool {
    match record.command.as_str() {
        OCCURRENCE => {
            let entity = record
                .resolved
                .get("created")
                .and_then(|ids| ids.first())
                .unwrap_or(&record.id);
            !projected.contains(entity.as_str())
        }
        FIT | MATE | PATTERN_LINEAR | PATTERN_CIRCULAR => true,
        _ => false,
    }
}

/// A standalone Part can only evaluate references to its own preceding features.
pub(super) fn require_local(
    entity: &str,
    part: &str,
    emitted: &BTreeSet<String>,
) -> Result<(), String> {
    let id = strip_part_prefix(part, entity);
    if id.contains('/') || !emitted.contains(id) {
        return Err(format!(
            "source `{entity}` must be built earlier in part `{part}`"
        ));
    }
    Ok(())
}

pub(super) fn collect_entity_ids(record: &Record) -> Vec<String> {
    let mut ids = Vec::new();
    let mut push = |id: &str| {
        if !id.is_empty() && !ids.iter().any(|seen| seen == id) {
            ids.push(id.to_owned());
        }
    };
    push(&record.id);
    for values in record.resolved.values() {
        for value in values {
            push(value);
        }
    }
    for key in ["id", "a", "b", "definition", "profile", "on"] {
        if let Some(id) = record.params.get(key).and_then(serde_json::Value::as_str) {
            push(id);
        }
    }
    if let Some(sections) = record
        .params
        .get("sections")
        .and_then(serde_json::Value::as_array)
    {
        for section in sections {
            if let Some(feature) = section.get("feature").and_then(serde_json::Value::as_str) {
                push(feature);
            }
        }
    }
    for role in ["parent", "child"] {
        if let Some(entity) = record
            .params
            .get(role)
            .and_then(|v| v.get("entity"))
            .and_then(serde_json::Value::as_str)
        {
            push(entity);
        }
    }
    ids
}
