//! A placement moves an existing body. An occurrence gives the placed body its own identity.
use std::sync::Arc;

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
    /// Position an existing feature's body within this part (`doc.place`).
    #[track_caller]
    pub fn place_feature(self, id: &str, target: &str, placement: Placement) -> Self {
        let qualified = self.resolve(target);
        let offset = placement.offset();
        let params = PlaceParams {
            id: qualified.clone(),
            x: offset[0],
            y: offset[1],
            z: offset[2],
            spin: placement.turn(),
            tilt: placement.tilt(),
            roll: placement.roll(),
        };
        self.push_infallible(id, PLACE, params.to_json(), Some(qualified))
    }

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

/// Instances share their definition's local coordinates. Only their placements differ.
#[derive(Default)]
pub(super) struct Instances {
    placed: BTreeMap<String, Placed>,
}

struct Placed {
    local: Arc<Body>,
    pose: Placement,
    definition: Option<String>,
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
        let current = self.placed.entry(target.clone()).or_insert_with(|| Placed {
            local: Arc::new(body.clone()),
            pose: Placement::origin(),
            definition: None,
        });
        let original = current.local.clone();
        if feature.command == OCCURRENCE {
            self.placed.insert(
                feature.id.qualified(),
                Placed {
                    local: original.clone(),
                    pose,
                    definition: Some(target),
                },
            );
        } else {
            current.pose = pose;
        }
        (pose, original)
    }

    /// An in-place edit operates on the local shape, even after a placement.
    pub(super) fn begin_edit(&self, target: &str, built: &mut BTreeMap<String, (Body, u64)>) {
        if let Some(placed) = self.placed.get(target)
            && let Some((body, _)) = built.get_mut(target)
        {
            *body = (*placed.local).clone();
        }
    }

    /// Cached and fresh edits both yield local geometry. Each instance keeps its pose.
    pub(super) fn refresh(
        &mut self,
        target: &str,
        body: Body,
        key: u64,
        built: &mut BTreeMap<String, (Body, u64)>,
    ) -> Body {
        let Some(current) = self.placed.get_mut(target) else {
            return body;
        };
        let original = Arc::new(body);
        current.local = original.clone();
        let result = current.pose.apply(&original);
        for (id, instance) in &mut self.placed {
            if instance.definition.as_deref() != Some(target) {
                continue;
            }
            instance.local = original.clone();
            let params = json!(instance.pose.occurrence(target, 1));
            let instance_key =
                crate::cache::key(cadio_kernel::VERSION, &[key], OCCURRENCE, &params);
            built.insert(id.clone(), (instance.pose.apply(&original), instance_key));
        }
        result
    }
}
