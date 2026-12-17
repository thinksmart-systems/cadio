//! A Boolean may replace every face ID. Keep the supporting face of the
//! stock or the cutter and resolve its surviving trim before each operation.
use super::super::{Recipe, boolean_params};
use super::{
    Body, EntityId, Feature, MOVE_FACES, OFFSET_FACES, REPLACE_FACE, Sense, Session, Vector3,
};
use cadio_kernel::direct::{FaceChange, support_planes};
use cadio_model::{Plane, Point3, Record, SurfaceDef, commands::BooleanParams};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(in crate::session) enum DirectEdit {
    Faces {
        targets: Vec<Support>,
        change: FaceChange,
    },
    Local {
        stock: bool,
        targets: Vec<Support>,
        change: FaceChange,
    },
    Chamfer {
        edges: Vec<EntityId>,
        bevel: super::Chamfer,
        generated_faces: Vec<EntityId>,
        round: Option<crate::session::Fillet>,
    },
    Untracked,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(in crate::session) enum Support {
    Stock { id: EntityId, normal: Vector3 },
    Bore { id: EntityId },
}

pub(in crate::session) struct Cut<'a> {
    stock: &'a Feature,
    tool: Option<&'a Feature>,
}

impl<'a> Cut<'a> {
    pub(in crate::session) fn new(session: &'a Session, params: &BooleanParams) -> Option<Self> {
        let stock = session.document_feature(&params.a)?;
        let tool = if params.tools.is_empty() {
            session.document_feature(&params.b)
        } else {
            None
        };
        Some(Self { stock, tool })
    }

    fn candidates(&self) -> impl Iterator<Item = Support> + '_ {
        let planes = self
            .stock
            .body
            .as_deref()
            .into_iter()
            .flat_map(support_planes)
            .map(|(id, plane)| Support::Stock {
                id,
                normal: plane.normal,
            });
        planes.chain(self.cutter().map(|(id, _)| Support::Bore { id }))
    }

    // The cutter's exterior cylinder becomes an inward-facing wall.
    // Its axial origin may slide to a cap when the intersection is trimmed.
    fn cutter(&self) -> Option<(EntityId, Cylinder)> {
        let tool = self.tool?;
        let (id, mut wall) = unique(cylinders(tool.body.as_deref()?, Sense::Forward))?;
        let point = tool.placement.apply(wall.origin);
        wall.axis = tool.placement.apply(wall.origin + wall.axis) - point;
        wall.origin = point;
        Some((id, wall))
    }
}

struct Cylinder {
    origin: Point3,
    axis: Vector3,
    radius: f64,
}

fn cylinders(body: &Body, sense: Sense) -> impl Iterator<Item = (EntityId, Cylinder)> + '_ {
    body.shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(move |f| f.sense == sense)
        .filter_map(|f| {
            let SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            } = *body.surface(f.surface)?
            else {
                return None;
            };
            Some((
                f.id,
                Cylinder {
                    origin,
                    axis,
                    radius,
                },
            ))
        })
}

fn unique<T>(mut candidates: impl Iterator<Item = T>) -> Option<T> {
    let candidate = candidates.next()?;
    candidates.next().is_none().then_some(candidate)
}

fn surviving_face(body: &Body, support: Plane) -> Option<EntityId> {
    unique(support_planes(body).filter_map(|(id, plane)| {
        ((plane.normal - support.normal).length() <= body.tolerance.angular()
            && support.offset_of(plane.origin).abs() <= body.tolerance.linear())
        .then_some(id)
    }))
}

impl Support {
    pub(super) fn local(body: &Body, id: EntityId) -> Option<Self> {
        if let Some((_, plane)) = support_planes(body).find(|(fid, _)| *fid == id) {
            let support = Self::Stock {
                id,
                normal: plane.normal,
            };
            return (support.local_face(body) == Some(id)).then_some(support);
        }
        let support = Self::Bore { id };
        support.local_face(body).map(|_| support)
    }

    pub(super) fn resolve_local(
        &mut self,
        body: &Body,
        changing_finish: bool,
    ) -> Result<EntityId, String> {
        let found = self
            .local_face(body)
            .ok_or("direct edit has no unique surviving support")?;
        if let Self::Stock { id, .. } = self
            && *id != found
        {
            if !changing_finish {
                return Err(format!("direct edit lost its support face {}", id.value()));
            }
            *id = found;
        }
        Ok(found)
    }

    fn local_face(self, body: &Body) -> Option<EntityId> {
        match self {
            // Finishes can replace a support with a new face. Only a unique
            // oriented support is safe across changes to the generating recipe.
            Self::Stock { normal, .. } => unique(support_planes(body).filter_map(|(id, plane)| {
                ((plane.normal - normal).length() <= body.tolerance.angular()).then_some(id)
            })),
            Self::Bore { id } => cylinders(body, Sense::Reversed)
                .find(|(fid, _)| *fid == id)
                .map(|_| id),
        }
    }

    fn surviving(self, cut: &Cut<'_>, body: &Body, previous: &[DirectEdit]) -> Option<EntityId> {
        let mut changes = Vec::new();
        for edit in previous {
            let DirectEdit::Faces { targets, change } = edit else {
                return None;
            };
            if targets.contains(&self) {
                changes.push(*change);
            }
        }
        match self {
            Self::Stock { id, normal } => {
                let stock = cut.stock;
                let source = stock.body.as_deref()?;
                let (found, local) = unique(support_planes(source).filter(|(_, plane)| {
                    (plane.normal - normal).length() <= source.tolerance.angular()
                }))?;
                if id != found {
                    return None;
                }
                let mut plane = stock.placement.apply_plane(local);
                for change in changes {
                    plane.origin = plane.origin
                        + match change {
                            FaceChange::Offset(distance) => plane.normal * distance,
                            FaceChange::Move(delta) => delta,
                            FaceChange::ToPlane(target) => target.origin - plane.origin,
                        };
                }
                surviving_face(body, plane)
            }
            Self::Bore { id } => {
                let (found, mut wall) = cut.cutter()?;
                if id != found {
                    return None;
                }
                for change in changes {
                    match change {
                        FaceChange::Offset(distance) => wall.radius -= distance,
                        FaceChange::Move(delta) => wall.origin = wall.origin + delta,
                        FaceChange::ToPlane(_) => return None,
                    }
                }
                let tol = body.tolerance;
                unique(cylinders(body, Sense::Reversed).filter_map(|(id, c)| {
                    (wall.axis.cross(c.axis).length() <= tol.angular()
                        && (wall.origin - c.origin).cross(wall.axis).length() <= tol.linear()
                        && (wall.radius - c.radius).abs() <= tol.linear())
                    .then_some(id)
                }))
            }
        }
    }
}

impl DirectEdit {
    pub(super) fn capture(
        cut: &Cut<'_>,
        current: &Body,
        previous: &[Self],
        faces: &[EntityId],
        change: FaceChange,
    ) -> Option<Self> {
        let targets = faces
            .iter()
            .map(|&face| {
                let plane = support_planes(current).find(|(id, _)| *id == face);
                let support = if let Some((_, selected)) = plane {
                    let source = cut.stock.body.as_deref()?;
                    let (id, local) = unique(support_planes(source).filter(|(_, local)| {
                        (cut.stock.placement.apply_plane(*local).normal - selected.normal).length()
                            <= current.tolerance.angular()
                    }))?;
                    Support::Stock {
                        id,
                        normal: local.normal,
                    }
                } else {
                    Support::Bore {
                        id: cut.cutter()?.0,
                    }
                };
                (support.surviving(cut, current, previous) == Some(face)).then_some(support)
            })
            .collect::<Option<_>>()?;
        Some(Self::Faces { targets, change })
    }

    pub(in crate::session) fn replay(
        &self,
        cut: &Cut<'_>,
        body: &Body,
        previous: &[Self],
    ) -> Result<Body, String> {
        let Self::Faces { targets, change } = self else {
            return Err("cannot rebuild without losing an unsupported direct edit".into());
        };
        let ids = targets
            .iter()
            .map(|target| target.resolve(cut, body, previous))
            .collect::<Result<Vec<_>, _>>()?;
        change
            .apply(body, &ids)
            .map(|(body, _)| body)
            .map_err(|error| format!("replay direct edit: {error}"))
    }
}

// A named parameter or configuration replays the whole program. Its cut
// can already have different faces before this record is dispatched.
// Store the original support in the record's resolved identities.
impl Support {
    fn key(self, recipe: &Recipe) -> Option<String> {
        match self {
            Self::Stock {
                id,
                normal: Vector3 { x, y, z },
            } => Some(format!(
                "{}/face/{}@{x},{y},{z}",
                recipe.params["a"].as_str()?,
                id.value()
            )),
            Self::Bore { id } => Some(format!(
                "{}/face/{}@bore",
                recipe.params["b"].as_str()?,
                id.value()
            )),
        }
    }

    fn resolve(
        self,
        cut: &Cut<'_>,
        body: &Body,
        previous: &[DirectEdit],
    ) -> Result<EntityId, String> {
        self.surviving(cut, body, previous).ok_or_else(|| {
            let (role, id) = match self {
                Self::Stock { id, .. } => ("stock", id),
                Self::Bore { id } => ("tool", id),
            };
            format!(
                "direct edit on {role} face {} has no unique surviving face",
                id.value()
            )
        })
    }
}

impl Session {
    pub(in crate::session) fn record_cut_faces(&self, record: &mut Record) {
        if matches!(
            record.command.as_str(),
            OFFSET_FACES | MOVE_FACES | REPLACE_FACE
        ) && let Some(id) = record.params["id"].as_str()
            && let Some(result) = self.document_feature(self.resolve_feature_alias(id))
            && let Some(recipe) = &result.recipe
            && let Some(DirectEdit::Faces { targets, .. }) = recipe.direct_edits.last()
            && let Some(keys) = targets
                .iter()
                .map(|s| s.key(recipe))
                .collect::<Option<Vec<_>>>()
        {
            record.resolved.insert("cut_faces".into(), keys);
        }
    }

    pub(in crate::session) fn resolve_cut_faces(
        &self,
        record: &Record,
    ) -> Result<serde_json::Value, String> {
        let mut params = record.params.clone();
        let Some(keys) = record.resolved.get("cut_faces") else {
            return Ok(params);
        };
        let invalid = "invalid direct edit cut reference";
        if !matches!(
            record.command.as_str(),
            OFFSET_FACES | MOVE_FACES | REPLACE_FACE
        ) {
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
        let cut = Cut::new(self, &boolean_params(recipe)?).ok_or(invalid)?;
        let body = result.body.as_deref().ok_or(invalid)?;
        let mut ids = Vec::new();
        for key in keys {
            let target = cut
                .candidates()
                .find(|s| s.key(recipe).as_ref() == Some(key))
                .ok_or_else(|| format!("direct edit lost cut face `{key}`"))?;
            ids.push(target.resolve(&cut, body, &recipe.direct_edits)?.value());
        }
        if record.command == REPLACE_FACE {
            let [id] = ids.as_slice() else {
                return Err(invalid.into());
            };
            params["face"] = serde_json::json!(id);
        } else {
            params["faces"] = serde_json::json!(ids);
        }
        Ok(params)
    }
}
