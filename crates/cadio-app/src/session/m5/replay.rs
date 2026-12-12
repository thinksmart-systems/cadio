//! A Boolean may replace every face ID. Keep the supporting face of the
//! stock and resolve its surviving trim before each direct operation.
use super::{Body, EntityId, Feature, MOVE_FACES, OFFSET_FACES, Sense, Session, Vector3};
use cadio_model::{Plane, Record, SurfaceDef};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(in crate::session) enum DirectEdit {
    Planar {
        targets: Vec<Support>,
        change: Change,
    },
    Untracked,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(in crate::session) enum Change {
    Offset(f64),
    Move(Vector3),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(in crate::session) struct Support {
    id: EntityId,
    normal: Vector3,
}

fn planes(body: &Body) -> impl Iterator<Item = (EntityId, Plane)> + '_ {
    body.shells.iter().flat_map(|s| &s.faces).filter_map(|f| {
        let SurfaceDef::Plane { origin, normal } = *body.surface(f.surface)? else {
            return None;
        };
        let outward = if f.sense == Sense::Forward {
            normal
        } else {
            normal * -1.
        };
        Some((f.id, Plane::new(origin, outward, Vector3::ZERO)))
    })
}

fn unique<T>(mut candidates: impl Iterator<Item = T>) -> Option<T> {
    let candidate = candidates.next()?;
    candidates.next().is_none().then_some(candidate)
}

fn surviving_face(body: &Body, support: Plane) -> Option<EntityId> {
    unique(planes(body).filter_map(|(id, plane)| {
        ((plane.normal - support.normal).length() <= body.tolerance.angular
            && support.offset_of(plane.origin).abs() <= body.tolerance.linear)
            .then_some(id)
    }))
}

impl Support {
    fn plane(self, stock: &Feature, previous: &[DirectEdit]) -> Option<Plane> {
        let body = stock.body.as_deref()?;
        let (id, local) =
            unique(planes(body).filter(|(_, plane)| {
                (plane.normal - self.normal).length() <= body.tolerance.angular
            }))?;
        if id != self.id {
            return None;
        }
        let mut plane = stock.placement.apply_plane(local);
        for edit in previous {
            let DirectEdit::Planar { targets, change } = edit else {
                return None;
            };
            if targets.contains(&self) {
                plane.origin = plane.origin
                    + match change {
                        Change::Offset(distance) => plane.normal * *distance,
                        Change::Move(delta) => *delta,
                    };
            }
        }
        Some(plane)
    }
}

impl DirectEdit {
    pub(super) fn capture(
        stock: &Feature,
        current: &Body,
        previous: &[Self],
        faces: &[EntityId],
        change: Change,
    ) -> Option<Self> {
        let source = stock.body.as_deref()?;
        let targets = faces
            .iter()
            .map(|&face| {
                let (_, selected) = planes(current).find(|(id, _)| *id == face)?;
                let (id, local) = unique(planes(source).filter(|(_, plane)| {
                    (stock.placement.apply_plane(*plane).normal - selected.normal).length()
                        <= current.tolerance.angular
                }))?;
                let target = Support {
                    id,
                    normal: local.normal,
                };
                let plane = target.plane(stock, previous)?;
                (surviving_face(current, plane)? == face).then_some(target)
            })
            .collect::<Option<_>>()?;
        Some(Self::Planar { targets, change })
    }

    pub(in crate::session) fn replay(
        &self,
        stock: &Feature,
        body: &Body,
        previous: &[Self],
    ) -> Result<Body, String> {
        let Self::Planar { targets, change } = self else {
            return Err("cannot rebuild without losing an unsupported direct edit".into());
        };
        let ids = targets
            .iter()
            .map(|target| target.resolve(stock, body, previous))
            .collect::<Result<Vec<_>, _>>()?;
        match change {
            Change::Offset(distance) => cadio_kernel::direct::offset_faces(body, &ids, *distance),
            Change::Move(delta) => cadio_kernel::direct::move_faces(body, &ids, *delta),
        }
        .map_err(|error| format!("replay direct edit: {error}"))
    }
}

// A named parameter or configuration replays the whole program. Its cut
// can already have different faces before this record is dispatched.
// Store the original support in the record's resolved identities.
impl Support {
    fn key(self, stock: &str) -> String {
        let Vector3 { x, y, z } = self.normal;
        format!("{stock}/face/{}@{x},{y},{z}", self.id.value())
    }

    fn resolve(
        self,
        stock: &Feature,
        body: &Body,
        previous: &[DirectEdit],
    ) -> Result<EntityId, String> {
        self.plane(stock, previous)
            .and_then(|plane| surviving_face(body, plane))
            .ok_or_else(|| {
                format!(
                    "direct edit on `{}` face {} has no unique surviving face",
                    stock.id,
                    self.id.value()
                )
            })
    }
}

impl Session {
    pub(in crate::session) fn record_stock_faces(&self, record: &mut Record) {
        if matches!(record.command.as_str(), OFFSET_FACES | MOVE_FACES)
            && let Some(id) = record.params["id"].as_str()
            && let Some(result) = self.document_feature(self.resolve_feature_alias(id))
            && let Some(recipe) = &result.recipe
            && let Some(DirectEdit::Planar { targets, .. }) = recipe.direct_edits.last()
            && let Some(stock) = recipe.params["a"].as_str()
        {
            record.resolved.insert(
                "stock_faces".into(),
                targets.iter().map(|s| s.key(stock)).collect(),
            );
        }
    }

    pub(in crate::session) fn resolve_stock_faces(
        &self,
        record: &Record,
    ) -> Result<serde_json::Value, String> {
        let mut params = record.params.clone();
        let Some(keys) = record.resolved.get("stock_faces") else {
            return Ok(params);
        };
        let invalid = "invalid direct edit stock reference";
        if !matches!(record.command.as_str(), OFFSET_FACES | MOVE_FACES) {
            return Err(invalid.into());
        }
        let id = params["id"].as_str().ok_or(invalid)?;
        let result = self
            .document_feature(self.resolve_feature_alias(id))
            .ok_or(invalid)?;
        let recipe = result
            .recipe
            .as_ref()
            .filter(|r| r.is_boolean())
            .ok_or(invalid)?;
        let stock = self
            .document_feature(recipe.params["a"].as_str().ok_or(invalid)?)
            .ok_or(invalid)?;
        let source = stock.body.as_deref().ok_or(invalid)?;
        let body = result.body.as_deref().ok_or(invalid)?;
        let mut ids = Vec::new();
        for key in keys {
            let target = planes(source)
                .map(|(id, plane)| Support {
                    id,
                    normal: plane.normal,
                })
                .find(|s| s.key(&stock.id) == *key)
                .ok_or_else(|| format!("direct edit lost stock face `{key}`"))?;
            ids.push(target.resolve(stock, body, &recipe.direct_edits)?.value());
        }
        params["faces"] = serde_json::json!(ids);
        Ok(params)
    }
}
