//! Use the same feature name for a placed body and for its definition.
use super::*;

impl LiftContext<'_> {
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
                CREATE_BODY
                    | CREATE_PROFILE
                    | CREATE_CYLINDER
                    | CREATE_SLOT
                    | REVOLVE
                    | BOOLEAN
                    | CUT
                    | SHELL
                    | MIRROR
                    | DATUM_PLANE
                    | DATUM_AXIS
                    | SWEEP
                    | LOFT
            );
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
                self.definitions
                    .entry(entity.clone())
                    .and_modify(|reference| *reference = None)
                    .or_insert_with(|| Some(format!("{part_name}/{final_id}")));
            }
            chosen_ids.insert(record_index, final_id);
        }

        chosen_ids
    }

    pub(super) fn definition<'b>(&'b self, name: &'b str) -> Result<&'b str, String> {
        match self.definitions.get(name) {
            Some(Some(qualified)) => Ok(qualified),
            Some(None) => Err(format!("more than one part defines `{name}`")),
            None => Ok(name),
        }
    }
}

/// A standalone Part can only evaluate references to its own preceding features.
pub(super) fn require_local(
    entity: &str,
    part: &str,
    emitted: &BTreeSet<&str>,
) -> Result<(), String> {
    let id = strip_part_prefix(part, entity);
    if id.contains('/') || !emitted.contains(id) {
        return Err(format!(
            "projection source `{entity}` must be built earlier in part `{part}`"
        ));
    }
    Ok(())
}
