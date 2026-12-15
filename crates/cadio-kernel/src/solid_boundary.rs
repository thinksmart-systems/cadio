//! Preserve which material region each closed shell bounds.
use std::collections::BTreeMap;

use cadio_model::{Body, Builder, EntityId, Shell, SolidBoundary};

use crate::{
    KernelError,
    classify::{PointLocation, classify_faces, sample_interior_point},
    mass::try_shell_volumes,
};

/// An owner lives in the same local ID space as the faces being copied.
pub(crate) fn copy_boundary(
    shell: &Shell,
    owners: &mut BTreeMap<EntityId, EntityId>,
    builder: &mut Builder,
) -> Option<SolidBoundary> {
    let mut remap = |id| *owners.entry(id).or_insert_with(|| builder.id());
    shell.boundary.map(|boundary| match boundary {
        SolidBoundary::Outer(id) => SolidBoundary::Outer(remap(id)),
        SolidBoundary::Void(id) => SolidBoundary::Void(remap(id)),
    })
}

/// The selected cells have already been stitched into connected shells.
/// A negative oriented shell cuts away material. Its nearest enclosing
/// positive shell owns it, even when the result contains disjoint solids.
pub(crate) fn assign_cavities(body: &mut Body, builder: &mut Builder) -> Result<(), KernelError> {
    if body.shells.len() < 2 {
        return Ok(());
    }
    // Geometry can be valid even for surfaces without a mass integral.
    // Leave those shells unassigned. Exchange still refuses an unowned void.
    let volumes: Vec<_> = match try_shell_volumes(body) {
        Ok(flux) => flux.collect(),
        Err(KernelError::Unsupported { .. }) => return Ok(()),
        Err(err) => return Err(err),
    };
    let mut roles = vec![None; volumes.len()];
    let ambiguous = KernelError::Ambiguous {
        predicate: "cavity containment",
    };
    if volumes.iter().any(|v| !v.is_finite()) {
        return Err(ambiguous);
    }
    for (i, &volume) in volumes.iter().enumerate() {
        if volume >= 0. {
            continue;
        }
        let point = body.shells[i]
            .faces
            .iter()
            .find_map(|face| sample_interior_point(body, face, body.tolerance))
            .ok_or(KernelError::Ambiguous {
                predicate: "cavity probe",
            })?
            .0;
        let mut parent = None;
        for (j, &outer) in volumes.iter().enumerate() {
            if outer <= -volume {
                continue;
            }
            let faces: Vec<_> = body.shells[j].faces.iter().collect();
            match classify_faces(body, &faces, point, body.tolerance)? {
                PointLocation::Outside => continue,
                PointLocation::OnBoundary { .. } => return Err(ambiguous),
                PointLocation::Inside => {
                    // Enclosing shells of a valid solid are nested. The one
                    // enclosing the least volume is the immediate parent.
                    if parent.is_none_or(|p| outer < volumes[p]) {
                        parent = Some(j);
                    }
                }
            }
        }
        let Some(j) = parent else {
            return Err(ambiguous);
        };
        let owner = *roles[j].get_or_insert_with(|| SolidBoundary::Outer(builder.id()));
        let SolidBoundary::Outer(owner) = owner else {
            return Err(ambiguous);
        };
        roles[i] = Some(SolidBoundary::Void(owner));
    }
    for (shell, role) in body.shells.iter_mut().zip(roles) {
        shell.boundary = role;
    }
    Ok(())
}
