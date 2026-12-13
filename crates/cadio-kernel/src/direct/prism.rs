//! Frozen transitional fast path for existing rectangular sweep recipes.
//!
//! Do not add shape or feature combinations here. Direct edits belong in the
//! general B-Rep surface edit and adjacency machinery in [`super`].
use crate::error::KernelError;
use cadio_model::{Body, EntityId, Plane};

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
