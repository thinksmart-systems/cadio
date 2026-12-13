//! A placement moves an existing body. An occurrence gives the placed body its own identity.
use super::*;

impl PlaceParams {
    pub(crate) fn read(command: &str, value: &Value) -> Result<(Self, Option<i64>), String> {
        if command == OCCURRENCE {
            let p: OccurrenceParams =
                serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
            Ok((
                Self {
                    id: p.definition,
                    x: p.x,
                    y: p.y,
                    z: p.z,
                    spin: p.spin,
                    tilt: p.tilt,
                    roll: p.roll,
                },
                Some(p.quantity),
            ))
        } else {
            Ok((Self::from_json(value)?, None))
        }
    }
}

impl Part {
    /// Place a named instance before a feature that uses it as a reference.
    #[track_caller]
    pub fn occurrence(
        self,
        id: &str,
        definition: &str,
        placement: Placement,
        quantity: u32,
    ) -> Result<Self, String> {
        let params = json!(placement.occurrence(&self.resolve(definition), quantity));
        cadio_model::commands::validate_assembly(OCCURRENCE, &params)?;
        self.push_feature(id, OCCURRENCE, params, None)
            .map_err(|error| error.to_string())
    }
}

use std::sync::Arc;

/// Instances share their definition's local coordinates. Only their placements differ.
#[derive(Default)]
pub(super) struct Instances {
    local: BTreeMap<String, Arc<Body>>,
    placements: BTreeMap<String, (String, Placement)>,
}

impl Instances {
    pub(super) fn place(
        &mut self,
        feature: &Feature,
        target: String,
        body: &Body,
        p: PlaceParams,
    ) -> (Placement, Arc<Body>) {
        let pose = Placement::at(mm(p.x), mm(p.y), mm(p.z))
            .turned(p.spin)
            .tilted(p.tilt)
            .rolled(p.roll);
        let original = self
            .local
            .entry(target.clone())
            .or_insert_with(|| Arc::new(body.clone()))
            .clone();
        if feature.command == OCCURRENCE {
            let id = feature.id.qualified();
            self.local.insert(id.clone(), original.clone());
            self.placements.insert(id, (target, pose));
        } else if let Some((_, current)) = self.placements.get_mut(&target) {
            *current = pose;
        }
        (pose, original)
    }

    /// Called for edits returned by the kernel and for edits answered from cache.
    pub(super) fn refresh(
        &mut self,
        target: &str,
        body: &Body,
        key: u64,
        built: &mut BTreeMap<String, (Body, u64)>,
    ) {
        self.local.remove(target);
        for (id, (definition, pose)) in &self.placements {
            if definition != target {
                continue;
            }
            let original = self
                .local
                .entry(definition.clone())
                .or_insert_with(|| Arc::new(body.clone()))
                .clone();
            self.local.insert(id.clone(), original);
            let params = json!(pose.occurrence(definition, 1));
            let instance_key =
                crate::cache::key(cadio_kernel::VERSION, &[key], OCCURRENCE, &params);
            built.insert(id.clone(), (pose.apply(body), instance_key));
        }
    }
}
