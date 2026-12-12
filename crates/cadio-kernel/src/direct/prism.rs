//! Replay planar displacements in the local frame of a rectangular sweep.
use crate::{Hole, Limit, error::KernelError};
use cadio_model::{
    Body, EntityId, Plane, Profile, Sense, SurfaceDef, Tolerance, TopologyJournal, Vector3,
};
use serde::{Deserialize, Serialize};

/// A displacement shared by direct editing and reconstruction.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum FaceChange {
    /// Signed distance along each outward normal.
    Offset(f64),
    /// A translation in body coordinates.
    Move(Vector3),
}

impl FaceChange {
    /// Apply the change to a boundary without a rectangular construction history.
    pub fn apply(
        self,
        body: &Body,
        ids: &[EntityId],
    ) -> Result<(Body, TopologyJournal), KernelError> {
        match self {
            Self::Offset(d) => super::offset_faces_journalled(body, ids, d),
            Self::Move(v) => super::move_faces_journalled(body, ids, v),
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

/// Signed changes to the low and high bounds in sketch coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shift {
    low: Vector3,
    high: Vector3,
    bore_offset: f64,
    bore_translation: Vector3,
}

impl Shift {
    /// Identify each selected support before the body is rebuilt.
    pub fn capture(body: &Body, faces: &[EntityId], change: FaceChange) -> Option<Self> {
        Self::capture_in(body, body.sweep?.plane, faces, change)
    }

    /// The original sketch frame still governs the plate after drilling consumes the sweep.
    pub fn capture_in(
        body: &Body,
        frame: Plane,
        faces: &[EntityId],
        change: FaceChange,
    ) -> Option<Self> {
        let mut shift = Self::default();
        for face in super::collect_selected_faces(body, faces).ok()? {
            let selected = super::find_face(body, face).ok()?;
            if selected.sense == Sense::Reversed
                && matches!(
                    body.surface(selected.surface),
                    Some(SurfaceDef::Cylinder { .. })
                )
            {
                match change {
                    FaceChange::Offset(distance) => shift.bore_offset = distance,
                    FaceChange::Move(delta) => shift.bore_translation = delta,
                }
                continue;
            }
            let (_, plane) = support_planes(body).find(|(id, _)| *id == face)?;
            let n = plane.normal;
            let amount = match change {
                FaceChange::Offset(d) => d,
                FaceChange::Move(delta) => delta.dot(n),
            };
            let (axis, sign) = [frame.x_axis, frame.y_axis(), frame.normal]
                .into_iter()
                .enumerate()
                .find_map(|(i, axis)| {
                    let dot = n.dot(axis);
                    (n.cross(axis).length() <= body.tolerance.angular).then_some((i, dot.signum()))
                })?;
            let side = if sign > 0. {
                &mut shift.high
            } else {
                &mut shift.low
            };
            match axis {
                0 => side.x += amount * sign,
                1 => side.y += amount * sign,
                _ => side.z += amount * sign,
            }
        }
        Some(shift)
    }

    /// A positive offset into the void reduces the drill radius.
    pub fn apply_to_drill(self, mut hole: Hole) -> Hole {
        hole.radius -= self.bore_offset;
        hole.centre_x += self.bore_translation.x;
        hole.centre_y += self.bore_translation.y;
        hole
    }
}

/// Regenerate a rectangular sweep with the displacements applied in edit order.
pub fn rectangle(
    mut plane: Plane,
    width: f64,
    height: f64,
    below: f64,
    above: f64,
    shifts: &[Shift],
) -> Result<Body, KernelError> {
    if !(width > 0. && height > 0. && below >= 0. && above >= 0. && below + above > 0.) {
        return Err(KernelError::Degenerate {
            what: "invalid rectangular sweep dimensions",
        });
    }
    let mut low = Vector3::new(-width / 2., -height / 2., -below);
    let mut high = Vector3::new(width / 2., height / 2., above);
    for shift in shifts {
        low = low + shift.low;
        high = high + shift.high;
        if high.x <= low.x || high.y <= low.y || high.z <= low.z {
            return Err(KernelError::Degenerate {
                what: "direct edit would collapse the plate",
            });
        }
    }
    let centre = (high + low) * 0.5;
    let size = high - low;
    // Both limits are positive distances from the sweep plane. A cap
    // may move across that plane without collapsing the plate.
    let z = if low.z < 0. && high.z > 0. {
        0.
    } else {
        centre.z
    };
    plane.origin = plane.point_at(centre.x, centre.y, z);
    crate::extrude_on(
        &Profile::rectangle(size.x, size.y),
        plane,
        Limit::offset(z - low.z),
        Limit::offset(high.z - z),
        Tolerance::default(),
    )
}

/// Recover the four longitudinal edges in the original rectangle's sketch order.
/// Drilling builds the box in world coordinates and discards the sweep metadata.
pub fn drilled_corners(body: &Body, plane: Plane) -> Result<Vec<EntityId>, KernelError> {
    let mut corners: Vec<_> = crate::fillet::parallel_edges(body, plane.normal)
        .into_iter()
        .filter(|&id| body.faces_of_edge(id).len() == 2)
        .filter_map(|id| {
            let vertex = body.vertex(body.edge(id)?.vertices[0])?;
            Some((id, plane.to_2d(vertex.point)))
        })
        .collect();
    if corners.len() != 4 {
        return Err(KernelError::Degenerate {
            what: "expected four longitudinal plate corners",
        });
    }
    // Profile::rectangle starts at lower left and goes counter-clockwise.
    corners.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    corners[..2].sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    corners[2..].sort_by(|a, b| b.1.x.total_cmp(&a.1.x));
    Ok(corners.into_iter().map(|(id, _)| id).collect())
}
