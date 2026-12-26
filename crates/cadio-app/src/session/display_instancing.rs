//! Shared `DefinitionId` display instancing builder for [`Session`].
//!
//! Converts each unique underlying part definition `Body` to local-space [`SceneEntity`] once,
//! selects deterministic screen-size [`cadio_viewer::LodTier`]s per visible occurrence, and populates a shared
//! [`DefinitionMeshBank`] + compact [`InstanceRecord`] table without cloning geometry per
//! occurrence.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use cadio_viewer::instancing::{
    DefinitionId, DefinitionMeshBank, IDENTITY_MAT4, InstanceRecord, InstancedScene,
    emphasis_to_flags, normal_matrix_from_model, select_lod_tier,
};
use cadio_viewer::{Bounds, CameraState, Emphasis, EntityId, SceneEntity, Vec3, Viewport};

use super::{Feature, Placement, Session, display, links};

/// Convert a rigid [`Placement`] into a column-major 4x4 affine matrix matching `Placement::apply`.
pub fn placement_to_model_matrix(placement: Placement) -> [[f32; 4]; 4] {
    if placement == Placement::default() {
        return IDENTITY_MAT4;
    }
    let o = placement.apply(cadio_model::Point3::new(0.0, 0.0, 0.0));
    let ex = placement.apply(cadio_model::Point3::new(1.0, 0.0, 0.0));
    let ey = placement.apply(cadio_model::Point3::new(0.0, 1.0, 0.0));
    let ez = placement.apply(cadio_model::Point3::new(0.0, 0.0, 1.0));
    [
        [
            (ex.x - o.x) as f32,
            (ex.y - o.y) as f32,
            (ex.z - o.z) as f32,
            0.0,
        ],
        [
            (ey.x - o.x) as f32,
            (ey.y - o.y) as f32,
            (ey.z - o.z) as f32,
            0.0,
        ],
        [
            (ez.x - o.x) as f32,
            (ez.y - o.y) as f32,
            (ez.z - o.z) as f32,
            0.0,
        ],
        [o.x as f32, o.y as f32, o.z as f32, 1.0],
    ]
}

struct LocalTemplate {
    entity: Arc<SceneEntity>,
    bounds: Bounds,
}

/// Populate a shared-definition [`InstancedScene`] for `session` at `(camera, viewport)`.
///
/// Every unique definition is extracted to local space once and tessellated once per active
/// [`cadio_viewer::LodTier`]. Visible occurrence ordering (`occurrence_id = 0..visible_count`)
/// matches [`Session::scene_shared`] identically so GPU identity-buffer picking has 1-to-1 parity.
pub fn build_instanced_scene(
    session: &Session,
    camera: &CameraState,
    viewport: Viewport,
) -> InstancedScene {
    let features = session.computed_features();
    let instance_ids: BTreeSet<&str> = features
        .iter()
        .filter(|f| f.occurrence_definition().is_some())
        .map(|f| f.id.as_str())
        .collect();
    let isolated = session
        .view()
        .isolated()
        .filter(|id| session.document_feature(id).is_some());
    let entity_visible = |feature: &Feature| -> bool {
        match isolated {
            Some(target) => !feature.suppressed && feature.id == target,
            None => !feature.suppressed && !feature.hidden,
        }
    };

    let selected_ids: BTreeSet<String> = session
        .view()
        .selection()
        .picks()
        .iter()
        .map(|pick| pick.entity.as_str().to_owned())
        .collect();

    let mut local_templates: BTreeMap<DefinitionId, LocalTemplate> = BTreeMap::new();
    let mut bank = DefinitionMeshBank::new();
    let mut instances = Vec::new();
    let mut occurrence_id: u32 = 0;

    for feature in features {
        if !entity_visible(feature) {
            continue;
        }
        let (def_id, body, placement) = if feature
            .occurrence_definition()
            .is_some_and(|id| instance_ids.contains(id))
        {
            let Some(placed) = links::placed_body(session, feature, |f| f.placement) else {
                continue;
            };
            (
                DefinitionId::new(placed.definition),
                placed.body,
                placed.placement,
            )
        } else if let Some(body) = feature.body.as_ref() {
            let def_name = feature
                .occurrence_definition()
                .unwrap_or(feature.id.as_str());
            (DefinitionId::new(def_name), body, feature.placement)
        } else {
            continue;
        };

        let template = local_templates.entry(def_id.clone()).or_insert_with(|| {
            let local = Arc::new(display::entity(body, "", true, Placement::default()));
            let bounds = local
                .bounds()
                .unwrap_or_else(|| Bounds::new(Vec3::ZERO, Vec3::ZERO));
            LocalTemplate {
                entity: local,
                bounds,
            }
        });

        let model_mat = placement_to_model_matrix(placement);
        let normal_mat = normal_matrix_from_model(model_mat);
        let lod = select_lod_tier(template.bounds, model_mat, camera, viewport);
        bank.get_or_build(&def_id, lod, &template.entity, camera, viewport);

        let emphasis = if selected_ids.contains(&feature.id) {
            Emphasis::Selected
        } else {
            Emphasis::Normal
        };

        instances.push(InstanceRecord {
            entity_id: EntityId::new(&feature.id),
            definition_id: def_id,
            lod,
            model_mat,
            normal_mat,
            occurrence_id,
            emphasis_flags: emphasis_to_flags(emphasis),
            color_tint: [1.0, 1.0, 1.0, 1.0],
        });
        occurrence_id = occurrence_id.saturating_add(1);
    }

    InstancedScene::new(bank, instances)
}

impl Session {
    /// Build a shared-definition, screen-size LOD [`InstancedScene`] for the current session.
    pub fn instanced_scene(&self, camera: &CameraState, viewport: Viewport) -> InstancedScene {
        build_instanced_scene(self, camera, viewport)
    }
}
