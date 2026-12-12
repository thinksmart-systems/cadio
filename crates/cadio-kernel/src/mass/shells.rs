//! Signed flux in a frame that moves with the solid.

use cadio_model::{Body, BodyKind, CurveDef, Sense, SurfaceDef, Vector3};

use super::{KernelError, refuse_unanswerable_face, volume_term};

/// Signed contributions in shell order. A void subtracts from its owner.
/// Check each solid before combining physical volumes across a product.
pub fn try_shell_volumes(body: &Body) -> Result<impl Iterator<Item = f64> + '_, KernelError> {
    refuse_unanswerable_face(body)?;
    let local = local_frame(body);
    Ok((0..body.shells.len()).map(move |index| {
        let body = local.as_ref().unwrap_or(body);
        let mut total = 0.;
        for face in &body.shells[index].faces {
            let term = volume_term(body, face, &body.surfaces[face.surface.0]);
            total += match face.sense {
                Sense::Forward => term,
                Sense::Reversed => -term,
            };
        }
        total
    }))
}

/// A closed shell has zero net vector area. Numerical trims leave a small
/// residual that otherwise multiplies the world translation in the flux.
/// The vertex mean follows rigid motion, even for an asymmetric trim.
fn local_frame(body: &Body) -> Option<Body> {
    if body.kind != BodyKind::Solid || body.vertices.is_empty() {
        return None;
    }
    // Keep the closed-form paths allocation free.
    let numerical = body
        .curves
        .iter()
        .any(|curve| matches!(curve, CurveDef::Nurbs(_) | CurveDef::CylinderSeam { .. }))
        || body.surfaces.iter().any(|surface| {
            matches!(
                surface,
                SurfaceDef::Nurbs(_)
                    | SurfaceDef::Torus { .. }
                    | SurfaceDef::Revolution { .. }
                    | SurfaceDef::Offset { .. }
            )
        });
    if !numerical {
        return None;
    }
    let offset = body.vertices.iter().fold(Vector3::ZERO, |sum, vertex| {
        sum + Vector3::from(vertex.point)
    }) * (-1. / body.vertices.len() as f64);
    (offset != Vector3::ZERO).then(|| body.translated([offset.x, offset.y, offset.z]))
}
