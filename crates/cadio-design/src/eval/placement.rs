//! Numeric ownership for placement calls.
use super::*;
impl TrackedPlacement {
    pub(super) fn origin_at(line: usize, active_loop: Option<usize>) -> Self {
        Self {
            placement: Placement::origin(),
            x: TrackedScalar::implicit(0.0, "Placement::origin() (implicit x)", line, active_loop),
            y: TrackedScalar::implicit(0.0, "Placement::origin() (implicit y)", line, active_loop),
            z: TrackedScalar::implicit(0.0, "Placement::origin() (implicit z)", line, active_loop),
            spin: TrackedScalar::implicit(0.0, "implicit spin (0.0)", line, active_loop),
            tilt: TrackedScalar::implicit(0.0, "implicit tilt (0.0)", line, active_loop),
            roll: TrackedScalar::implicit(0.0, "implicit roll (0.0)", line, active_loop),
        }
    }

    pub(super) fn fields(&self, active_loop: Option<usize>) -> Vec<FieldRecordEntry> {
        [
            ("x", &self.x),
            ("y", &self.y),
            ("z", &self.z),
            ("spin", &self.spin),
            ("tilt", &self.tilt),
            ("roll", &self.roll),
        ]
        .into_iter()
        .map(|(key, scalar)| FieldRecordEntry {
            json_key: key.to_owned(),
            ownership: scalar.to_ownership(active_loop, key),
            binding_expr: scalar.as_binding_expr(),
        })
        .collect()
    }
}

/// Each binding targets the frame where its Rust statement declared it.
pub(super) fn mount_fields(
    assemblies: &[TrackedAssembly],
    leaf: &crate::assembly::Leaf,
    mate: Option<&String>,
    line: usize,
) -> Option<FeatureMeta> {
    let (&(index, slot), parents) = leaf.path.split_last()?;
    let mut meta = if let Some(id) = mate {
        locked_placement_meta(leaf.local, line, &format!("solved by mate `{id}`"))
    } else {
        assemblies[index].occurrence_metas.get(slot)?.clone()
    };
    for (depth, &(parent, mount)) in parents.iter().enumerate() {
        let source = &assemblies[parent].occurrence_metas[mount];
        for mut field in source.fields.iter().cloned() {
            field.json_key = format!("assembly_path[{}].placement.{}", depth + 1, field.json_key);
            meta.fields.push(field);
        }
    }
    Some(meta)
}
