//! Assemble scene geometry in the view of the document being edited.
use super::{
    Feature, PENDING_ID, Placement, Session, ViewState, apply_radial_explode, display, fixture,
};

impl Session {
    /// A preview owns the candidate geometry. The open tab owns the view.
    pub(crate) fn preview_scene(&self, candidate: &Self) -> Vec<cadio_viewer::SceneEntity> {
        candidate.build_scene_with_overrides(&self.view, None)
    }

    pub(super) fn build_scene_with_overrides(
        &self,
        view: &ViewState,
        overrides: Option<&std::collections::BTreeMap<String, Placement>>,
    ) -> Vec<cadio_viewer::SceneEntity> {
        let features = self.computed_features();
        // A feature being built already takes its place, so the committed bodies
        // make room for it instead of being pushed aside when it lands.
        let slots = features.len() + usize::from(self.pending.is_some());
        // Fixture features are laid out as a group, so their positions still make
        // room for a preview; kernel bodies stand where the kernel put them.
        let fixtures: Vec<Feature> = features
            .iter()
            .filter(|feature| feature.body.is_none() && feature.geometry)
            .cloned()
            .collect();
        let mut placed = fixture::bodies(&fixtures, slots).into_iter();
        let isolated = view
            .isolated()
            .filter(|id| self.document_feature(id).is_some());
        let entity_visible = |feature: &Feature| -> bool {
            match isolated {
                Some(target) => !feature.suppressed && feature.id == target,
                None => !feature.suppressed && !feature.hidden,
            }
        };
        let mut scene: Vec<cadio_viewer::SceneEntity> = features
            .iter()
            .filter_map(|feature| match feature.body.as_ref() {
                Some(body) => {
                    let placement = overrides
                        .and_then(|map| map.get(&feature.id).copied())
                        .unwrap_or(feature.placement);
                    Some(display::entity(
                        body,
                        &feature.id,
                        entity_visible(feature),
                        placement,
                    ))
                }
                None if feature.geometry => placed.next().map(|mut entity| {
                    entity.visible = entity_visible(feature);
                    entity
                }),
                None => None,
            })
            .collect();
        if view.explode > 0.0 {
            apply_radial_explode(&mut scene, view.explode);
        }
        if let Some(pending) = self.pending.as_ref()
            && let Some(body) = pending.body.as_ref()
        {
            let mut entity = display::entity(body, PENDING_ID, true, Placement::default());
            entity.emphasis = cadio_viewer::Emphasis::Preselected;
            scene.push(entity);
        }
        scene
    }
}
