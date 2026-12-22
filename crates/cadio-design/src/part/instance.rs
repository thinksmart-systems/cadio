//! A placement moves an existing body. An occurrence gives the placed body its own identity.
use std::sync::Arc;

use super::*;

impl CylinderParams {
    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "expected object for doc.create_cylinder".to_owned())?;
        Ok(Self {
            radius: obj.get("radius").and_then(Value::as_f64).unwrap_or(10.0),
            height: obj.get("height").and_then(Value::as_f64).unwrap_or(20.0),
            name: obj
                .get("name")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
        })
    }

    pub(crate) fn to_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("radius".to_owned(), json!(self.radius));
        map.insert("height".to_owned(), json!(self.height));
        if let Some(name) = &self.name {
            map.insert("name".to_owned(), json!(name));
        }
        Value::Object(map)
    }
}

impl PlaceParams {
    pub(crate) fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value
            .as_object()
            .ok_or_else(|| "expected object for doc.place".to_owned())?;
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "doc.place missing `id`".to_owned())?
            .to_owned();
        Ok(Self {
            id,
            x: obj.get("x").and_then(Value::as_f64).unwrap_or(0.0),
            y: obj.get("y").and_then(Value::as_f64).unwrap_or(0.0),
            z: obj.get("z").and_then(Value::as_f64).unwrap_or(0.0),
            spin: obj.get("spin").and_then(Value::as_f64).unwrap_or(0.0),
            tilt: obj.get("tilt").and_then(Value::as_f64).unwrap_or(0.0),
            roll: obj.get("roll").and_then(Value::as_f64).unwrap_or(0.0),
        })
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "x": self.x,
            "y": self.y,
            "z": self.z,
            "spin": self.spin,
            "tilt": self.tilt,
            "roll": self.roll,
        })
    }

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

impl Part {
    /// Arrange the new body to the right of another body, preserving the layout on resize.
    pub fn beside(mut self, other: &str) -> Result<Self, String> {
        let previous = self.resolve(other);
        // A constrained sketch ends with its paired constraint command.
        let end = self.features.len()
            - usize::from(
                self.features
                    .last()
                    .is_some_and(|f| f.command == SET_CONSTRAINTS),
            );
        let Some((feature, earlier)) = self.features[..end].split_last_mut() else {
            return Err("beside needs a new body".into());
        };
        if !Record::can_arrange(&feature.command, &feature.params)
            || feature.beside.is_some()
            || !earlier.iter().any(|f| {
                f.id.qualified() == previous
                    && f.target.is_none()
                    && !matches!(f.command.as_str(), DATUM_PLANE | DATUM_AXIS)
            })
        {
            return Err(format!("cannot arrange this feature beside `{other}`"));
        }
        feature.beside = Some(previous);
        Ok(self)
    }
}

impl Instances {
    pub(super) fn adjacent(
        &mut self,
        id: &str,
        body: Body,
        neighbour: &str,
        previous: &Body,
    ) -> (Body, Placement) {
        let (previous, x) = self
            .placed
            .get(neighbour)
            .map(|p| (p.local.as_ref(), p.pose.offset()[0]))
            .unwrap_or((previous, 0.));
        let pose = Placement::at(
            mm(previous.adjacent_x(x, body.layout_width())),
            mm(0.),
            mm(0.),
        );
        let result = pose.apply(&body);
        self.placed.insert(
            id.to_owned(),
            Placed {
                local: Arc::new(body),
                pose,
                definition: None,
            },
        );
        (result, pose)
    }
}

impl Part {
    /// The named parameter expressions declared on this part.
    pub fn parameters(&self) -> &BTreeMap<String, String> {
        &self.parameters
    }

    /// The parameter bindings declared on this part.
    pub fn bindings(&self) -> &BTreeMap<String, String> {
        &self.bindings
    }

    /// Assign a persisted PBR material preset or loaded pack name to an entity on this part.
    pub fn material(mut self, entity: impl Into<String>, material: impl Into<String>) -> Self {
        let raw_entity = entity.into();
        let qualified = self.resolve(&raw_entity);
        self.entity_materials.insert(qualified, material.into());
        self
    }

    /// Assign a persisted PBR material preset to the most recently created body feature on this part.
    pub fn with_material(mut self, material: impl Into<String>) -> Self {
        if let Some(last) = self.last_body_feature_id() {
            self.entity_materials.insert(last, material.into());
        }
        self
    }

    /// The qualified ID of the most recent body-creating or body-modifying feature, if any.
    pub(crate) fn last_body_feature_id(&self) -> Option<String> {
        self.features
            .iter()
            .rfind(|feature| {
                !matches!(
                    feature.command.as_str(),
                    cadio_model::commands::DIMENSION
                        | cadio_model::commands::DATUM_PLANE
                        | cadio_model::commands::DATUM_AXIS
                        | SET_CONSTRAINTS
                        | SET_HIDDEN
                )
            })
            .map(|feature| {
                feature
                    .target
                    .clone()
                    .unwrap_or_else(|| feature.id.qualified())
            })
    }

    /// Persisted per-entity material assignments declared on this part.
    pub fn entity_materials(&self) -> &BTreeMap<String, String> {
        &self.entity_materials
    }
}
