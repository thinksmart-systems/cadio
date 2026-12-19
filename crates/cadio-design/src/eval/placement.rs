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
    part_local: Option<&Placement>,
) -> Option<FeatureMeta> {
    let (&(index, slot), parents) = leaf.path.split_last()?;
    let mut meta = if let Some(id) = mate {
        locked_placement_meta(leaf.local, line, &format!("solved by mate `{id}`"))
    } else if part_local.is_some_and(|placement| *placement != Placement::origin()) {
        locked_placement_meta(leaf.local, line, "composed with part placement")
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

/// A generated coordinate stays locked against literal edits. Its driving
/// dimensions still belong to the document and must survive a clean rebuild.
fn combination<'a>(terms: impl Iterator<Item = (f64, &'a TrackedScalar)>) -> Option<String> {
    let mut driven = false;
    let mut parts = Vec::new();
    for (factor, scalar) in terms {
        if factor == 0.0 {
            continue;
        }
        if let Some(expr) = scalar.as_binding_expr() {
            driven = true;
            parts.push(if factor == 1. {
                expr
            } else {
                format!("{factor} * ({expr})")
            });
        } else if scalar.value != 0. {
            parts.push((factor * scalar.value).to_string());
        }
    }
    driven.then(|| parts.join(" + "))
}

pub(super) fn bind_linear(
    meta: &mut FeatureMeta,
    seed: &TrackedPlacement,
    spacing: &TrackedScalar,
    step: [f64; 3],
) {
    for (field, (coord, factor)) in meta
        .fields
        .iter_mut()
        .zip([&seed.x, &seed.y, &seed.z].into_iter().zip(step))
    {
        field.binding_expr = combination([(1., coord), (factor, spacing)].into_iter());
    }
    for (field, angle) in meta
        .fields
        .iter_mut()
        .skip(3)
        .zip([&seed.spin, &seed.tilt, &seed.roll])
    {
        field.binding_expr = angle.as_binding_expr();
    }
}

/// For a fixed axis direction and sweep the position is R*seed + (I-R)*origin.
pub(super) fn bind_circular(
    meta: &mut FeatureMeta,
    seed: &TrackedPlacement,
    origin: &[TrackedScalar; 3],
    rotation: [[f64; 3]; 3],
) {
    for (i, (field, row)) in meta.fields.iter_mut().zip(rotation).enumerate() {
        let rotated = row.into_iter().zip([&seed.x, &seed.y, &seed.z]);
        let pivot = row
            .into_iter()
            .enumerate()
            .map(|(j, r)| f64::from(i == j) - r)
            .zip(origin);
        field.binding_expr = combination(rotated.chain(pivot));
    }
}
