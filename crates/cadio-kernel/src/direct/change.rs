//! Replayable changes to a boundary, independent of how the body was built.
use crate::error::KernelError;
use cadio_model::{Body, EntityId, Plane, Sense, SurfaceDef, TopologyJournal, Vector3};
use serde::{Deserialize, Serialize};

/// A displacement shared by direct editing and reconstruction.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum FaceChange {
    /// Signed distance along each outward normal.
    Offset(f64),
    /// A translation in body coordinates.
    Move(Vector3),
    /// A parallel replacement stays at an absolute position when the source changes.
    ToPlane(Plane),
}

impl FaceChange {
    /// Capture a single support that can be pushed up to the stated plane.
    pub fn parallel_replacement(
        body: &Body,
        id: EntityId,
        surface: &SurfaceDef,
        sense: Sense,
    ) -> Option<Self> {
        let SurfaceDef::Plane { origin, normal } = *surface else {
            return None;
        };
        let face = super::find_face(body, id).ok()?;
        let SurfaceDef::Plane { normal: source, .. } = *body.surface(face.surface)? else {
            return None;
        };
        if face.sense != sense || (source - normal).length() > body.tolerance.angular() {
            return None;
        }
        let (_, plane) = support_planes(body).find(|(fid, _)| *fid == id)?;
        Some(Self::ToPlane(Plane { origin, ..plane }))
    }

    /// Apply the change to the selected faces and report topology changes.
    pub fn apply(
        self,
        body: &Body,
        ids: &[EntityId],
    ) -> Result<(Body, TopologyJournal), KernelError> {
        match self {
            Self::Offset(d) => super::offset_faces_journalled(body, ids, d),
            Self::Move(v) => super::move_faces_journalled(body, ids, v),
            Self::ToPlane(target) => {
                let (_, plane) = support_planes(body)
                    .find(|(id, plane)| {
                        ids == [*id]
                            && (plane.normal - target.normal).length() <= body.tolerance.angular()
                    })
                    .ok_or(KernelError::Degenerate {
                        what: "replacement plane lost its parallel support",
                    })?;
                super::offset_faces_journalled(body, ids, plane.offset_of(target.origin))
            }
        }
    }
}

/// Planar faces with their outward support planes.
pub fn support_planes(body: &Body) -> impl Iterator<Item = (EntityId, Plane)> + '_ {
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
