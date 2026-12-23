//! Keep the resolved bevel on the generating edges of a rectangular sweep.
use super::{Body, DirectEdit, EntityId, Feature, Session, Tolerance};
use cadio_kernel::{KernelError, blend};
use cadio_model::commands::CREATE_BODY;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(in crate::session) enum Chamfer {
    Equal(f64),
    Asymmetric {
        face: EntityId,
        a: f64,
        b: f64,
    },
    Angled {
        face: EntityId,
        distance: f64,
        angle: f64,
    },
}

impl Chamfer {
    pub(in crate::session) fn apply(
        self,
        body: &Body,
        edges: &[EntityId],
    ) -> Result<blend::BlendResult, KernelError> {
        let tol = Tolerance::default();
        match self {
            Self::Equal(d) => blend::chamfer_edges(body, edges, d, tol),
            Self::Asymmetric { face, a, b } => {
                blend::chamfer_edges_asymmetric(body, edges, face, a, b, tol)
            }
            Self::Angled {
                face,
                distance,
                angle,
            } => blend::chamfer_edges_distance_angle(body, edges, face, distance, angle, tol),
        }
    }
}

impl Session {
    pub(in crate::session) fn commit_chamfer(
        &mut self,
        index: usize,
        result: blend::BlendResult,
        edges: Vec<EntityId>,
        bevel: Chamfer,
    ) -> Result<Feature, String> {
        let feature = &self.document.features[index];
        // An unchanged rectangular profile generates the same edge IDs at every size.
        // Never reinterpret them as positions on a different construction.
        if feature.top_fillet.is_none()
            && feature.four_edge.is_none()
            && let Some(mut recipe) = feature.recipe.clone().filter(|r| r.command == CREATE_BODY)
        {
            let generated_faces = result
                .body
                .shells
                .iter()
                .flat_map(|s| &s.faces)
                .map(|f| f.id)
                .filter(|id| {
                    result
                        .journal
                        .changes()
                        .contains(&cadio_model::TopologyChange::Created { id: *id })
                })
                .collect();
            recipe.direct_edits.push(DirectEdit::Chamfer {
                generated_faces,
                edges,
                bevel,
                round: feature.fillet.clone(),
            });
            let size = Self::body_extent(&result.body) as f32;
            return self.commit_body_edit(index, result.body, Some(&result.journal), |feature| {
                // This round belongs before the bevel, not on the rebuilt result.
                feature.fillet = None;
                feature.recipe = Some(recipe);
                feature.size = size;
            });
        }
        self.apply_body_edit(index, result.body, None, Some(&result.journal))
    }
}

impl crate::session::Recipe {
    /// Returns true if `face_id` was created by a direct chamfer edit on this recipe.
    pub(crate) fn is_generated_bevel_face(&self, face_id: u64) -> bool {
        self.direct_edits.iter().any(|edit| {
            matches!(
                edit,
                DirectEdit::Chamfer {
                    generated_faces,
                    ..
                } if generated_faces.iter().any(|id| id.value() == face_id)
            )
        })
    }
}
