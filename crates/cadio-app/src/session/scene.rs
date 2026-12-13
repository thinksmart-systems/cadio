//! Assemble scene geometry in the view of the document being edited.
use super::{
    Feature, PENDING_ID, Placement, Session, ViewState, apply_radial_explode, display, fixture,
};

use cadio_viewer::SceneEntity;
use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

struct DisplaySource {
    body: Weak<cadio_model::Body>,
    placement: Placement,
    index: usize,
}

pub(super) struct CachedScene {
    key: u64,
    entities: Vec<SceneEntity>,
    bodies: BTreeMap<String, DisplaySource>,
}

impl CachedScene {
    fn new(key: u64, session: &Session, scene: &[SceneEntity]) -> Self {
        let mut bodies = BTreeMap::new();
        // Explode translates the displayed vertices relative to the whole assembly.
        // Only cache source placements before any such translation.
        if session.view.explode == 0.0 {
            let slots: BTreeMap<_, _> = scene
                .iter()
                .enumerate()
                .map(|(i, entity)| (entity.id.to_string(), i))
                .collect();
            for feature in session.computed_features() {
                if let Some(body) = &feature.body
                    && let Some(&index) = slots.get(&feature.id)
                {
                    bodies.insert(
                        feature.id.clone(),
                        DisplaySource {
                            body: Arc::downgrade(body),
                            placement: feature.placement,
                            index,
                        },
                    );
                }
            }
        }
        Self {
            key,
            entities: scene.to_vec(),
            bodies,
        }
    }

    fn unchanged(
        &self,
        id: &str,
        body: &Arc<cadio_model::Body>,
        placement: Placement,
    ) -> Option<&SceneEntity> {
        let source = self.bodies.get(id)?;
        (placement == source.placement && Arc::ptr_eq(&source.body.upgrade()?, body))
            .then(|| &self.entities[source.index])
    }
}

impl Session {
    /// The geometry the document shows: its bodies, plus the feature being
    /// built while there is one. The preview is not in the document, so this is
    /// the only place it enters the picture.
    pub fn scene(&self) -> Vec<SceneEntity> {
        let _guard = crate::trace::Guard::new(crate::trace::start(), "scene");
        // Building it is the most expensive thing a frame does — every body sampled, banded and
        // triangulated — and it was being rebuilt for every reader, every frame: picking, the
        // compass, the bounds and the paint all asked. The key names only what the scene depends on,
        // so a camera move does not throw it away.
        let key = self.scene_key();
        let mut cache = self.scene_cache.borrow_mut();
        if let Some(cached) = cache.as_ref()
            && cached.key == key
        {
            return cached.entities.clone();
        }
        let scene = self.build_scene_with_overrides(&self.view, None, None);
        *cache = Some(CachedScene::new(key, self, &scene));
        scene
    }

    /// Build a read-only scene snapshot with temporary per-entity placement overrides (used by
    /// live single-joint DOF drag previews without mutating `Session`).
    pub fn scene_with_placement_overrides(
        &self,
        overrides: &BTreeMap<String, Placement>,
    ) -> Vec<SceneEntity> {
        self.build_scene_with_overrides(
            &self.view,
            Some(overrides),
            self.scene_cache.borrow().as_ref(),
        )
    }

    /// A preview owns the candidate geometry. The open tab owns the view.
    pub(crate) fn preview_scene(&self, candidate: &Self) -> Vec<SceneEntity> {
        candidate.build_scene_with_overrides(&self.view, None, self.scene_cache.borrow().as_ref())
    }

    fn build_scene_with_overrides(
        &self,
        view: &ViewState,
        overrides: Option<&BTreeMap<String, Placement>>,
        cache: Option<&CachedScene>,
    ) -> Vec<SceneEntity> {
        let features = self.computed_features();
        // A feature being built already takes its place, so the committed bodies
        // make room for it instead of being pushed aside when it lands.
        let slots = features.len() + usize::from(self.pending.is_some());
        // Fixture features are laid out as a group, so their positions still make
        // room for a preview; kernel bodies stand where the kernel put them.
        let instances: std::collections::BTreeSet<_> = features
            .iter()
            .filter(|f| f.occurrence_definition().is_some())
            .map(|f| f.id.as_str())
            .collect();
        let placement_for = |feature: &Feature| {
            overrides
                .and_then(|map| map.get(&feature.id).copied())
                .unwrap_or(feature.placement)
        };
        let fixtures: Vec<Feature> = features
            .iter()
            .filter(|feature| {
                feature.body.is_none()
                    && feature.geometry
                    && !instances.contains(feature.id.as_str())
            })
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
        let mut scene: Vec<SceneEntity> = features
            .iter()
            .filter_map(|feature| match feature.body.as_ref() {
                _ if feature
                    .occurrence_definition()
                    .is_some_and(|id| instances.contains(id)) =>
                {
                    let (body, placement) =
                        super::links::nested_body(self, feature, placement_for)?;
                    Some(display::entity(
                        body,
                        &feature.id,
                        entity_visible(feature),
                        placement,
                    ))
                }
                Some(body) => {
                    let placement = placement_for(feature);
                    if let Some(previous) =
                        cache.and_then(|scene| scene.unchanged(&feature.id, body, placement))
                    {
                        let mut entity = previous.clone();
                        entity.visible = entity_visible(feature);
                        return Some(entity);
                    }
                    Some(display::entity(
                        body,
                        &feature.id,
                        entity_visible(feature),
                        placement,
                    ))
                }
                None if feature.geometry && !instances.contains(feature.id.as_str()) => {
                    placed.next().map(|mut entity| {
                        entity.visible = entity_visible(feature);
                        entity
                    })
                }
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
