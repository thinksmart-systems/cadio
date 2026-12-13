//! An immutable patch preview shared by both desktop hosts.
use crate::session::{Registry, Session};
use cadio_viewer::{Emphasis, SceneEntity, Vec3};
use serde_json::Value;
use std::collections::BTreeMap;

pub(crate) const PATCH_ADDED_PREFIX: &str = "patch_add:";
pub(crate) const PATCH_MODIFIED_PREFIX: &str = "patch_mod:";

#[derive(Clone, Debug)]
pub(crate) struct PendingPatchReview {
    pub path: String,
    pub review: crate::session::builtin::PatchReview,
    pub base_revision: u64,
    pub base_digest: String,
    pub added_entities: Vec<SceneEntity>,
    pub modified_entities: Vec<SceneEntity>,
    pub hidden_sources: Vec<String>,
    pub added_ids: Vec<String>,
    pub removed_ids: Vec<String>,
    pub modified_ids: Vec<String>,
    pub removed_wireframes: Vec<Vec<Vec3>>,
    pub record_to_entity: BTreeMap<String, String>,
}

impl PendingPatchReview {
    pub fn has_drift(&self, session: &crate::session::Session) -> bool {
        !self.review.drift.is_empty()
            || session.revision() != self.base_revision
            || crate::session::program::save(session).digest().to_string() != self.base_digest
    }

    pub fn drift_reasons(&self, session: &crate::session::Session) -> Vec<String> {
        let mut reasons = self.review.drift.clone();
        let current_rev = session.revision();
        let current_digest = crate::session::program::save(session).digest().to_string();
        if current_rev != self.base_revision || current_digest != self.base_digest {
            reasons.push(format!(
                "document mutated since patch creation (rev {} -> {current_rev})",
                self.base_revision
            ));
        }
        reasons
    }
}

impl PendingPatchReview {
    pub(crate) fn project(&self, scene: &mut Vec<SceneEntity>) {
        for entity in scene.iter_mut() {
            let id = entity.id.to_string();
            if self.hidden_sources.iter().any(|hidden| hidden == &id) {
                entity.visible = false;
            }
        }
        scene.extend(self.added_entities.iter().cloned());
        scene.extend(self.modified_entities.iter().cloned());
    }

    pub(crate) fn new(
        session: &Session,
        registry: &Registry,
        path: String,
        review: crate::session::builtin::PatchReview,
    ) -> Self {
        let proposed_doc = cadio_model::Document::parse(&review.text).ok();
        let replayed = proposed_doc.as_ref().and_then(|doc| {
            crate::session::program::replay_editable(
                registry,
                doc,
                crate::session::program::ReplayLocation::file(&path),
            )
            .ok()
        });

        let mut record_to_entity = BTreeMap::new();
        let insert_record_mapping =
            |record: &cadio_model::Record, dest: &mut BTreeMap<String, String>| {
                if let Some(created) = record.resolved.get("created")
                    && created.len() == 1
                {
                    dest.insert(record.id.clone(), created[0].clone());
                } else if let Some(target) = record.resolved.get("target")
                    && target.len() == 1
                {
                    dest.entry(record.id.clone())
                        .or_insert_with(|| target[0].clone());
                } else {
                    let extracted = extract_entity_params(&record.params);
                    if extracted.len() == 1 {
                        dest.entry(record.id.clone())
                            .or_insert_with(|| extracted[0].clone());
                    }
                }
            };
        for record in &crate::session::program::save(session).program {
            insert_record_mapping(record, &mut record_to_entity);
        }
        if let Some(doc) = proposed_doc.as_ref() {
            for record in &doc.program {
                insert_record_mapping(record, &mut record_to_entity);
            }
        }
        if let Some(replayed_session) = replayed.as_ref() {
            for record in &crate::session::program::save(replayed_session).program {
                insert_record_mapping(record, &mut record_to_entity);
            }
        }

        let mut added_entities = Vec::new();
        let mut modified_entities = Vec::new();
        let mut hidden_sources = Vec::new();
        let mut added_ids = Vec::new();
        let mut removed_ids = Vec::new();
        let mut modified_ids = Vec::new();
        let mut removed_wireframes = Vec::new();

        if let Some(replayed_session) = replayed.as_ref() {
            let base_features: BTreeMap<String, &crate::session::Feature> = session
                .features()
                .iter()
                .map(|feature| (feature.id.clone(), feature))
                .collect();
            let proposed_features: BTreeMap<String, &crate::session::Feature> = replayed_session
                .features()
                .iter()
                .map(|feature| (feature.id.clone(), feature))
                .collect();
            let base_scene = session.scene();
            let proposed_scene = replayed_session.scene();

            for feature in replayed_session.features() {
                if feature.suppressed || feature.hidden {
                    continue;
                }
                let proposed_ent = proposed_scene
                    .iter()
                    .find(|entity| entity.visible && entity.id.to_string() == feature.id)
                    .cloned();
                match base_features.get(&feature.id) {
                    None => {
                        added_ids.push(feature.id.clone());
                        if let Some(mut ent) = proposed_ent {
                            ent.id = cadio_viewer::EntityId::new(&format!(
                                "{PATCH_ADDED_PREFIX}{}",
                                feature.id
                            ));
                            ent.emphasis = Emphasis::Preselected;
                            added_entities.push(ent);
                        }
                    }
                    Some(old) if old.suppressed || old.hidden => {
                        added_ids.push(feature.id.clone());
                        if let Some(mut ent) = proposed_ent {
                            ent.id = cadio_viewer::EntityId::new(&format!(
                                "{PATCH_ADDED_PREFIX}{}",
                                feature.id
                            ));
                            ent.emphasis = Emphasis::Preselected;
                            added_entities.push(ent);
                        }
                    }
                    Some(old) if *old != feature => {
                        modified_ids.push(feature.id.clone());
                        hidden_sources.push(feature.id.clone());
                        if let Some(mut ent) = proposed_ent {
                            ent.id = cadio_viewer::EntityId::new(&format!(
                                "{PATCH_MODIFIED_PREFIX}{}",
                                feature.id
                            ));
                            ent.emphasis = Emphasis::Preselected;
                            modified_entities.push(ent);
                        }
                    }
                    Some(_) => {}
                }
            }

            for old in session.features() {
                if old.suppressed || old.hidden {
                    continue;
                }
                let removed = match proposed_features.get(&old.id) {
                    None => true,
                    Some(next) => next.suppressed || next.hidden,
                };
                if removed {
                    removed_ids.push(old.id.clone());
                    if let Some(base_ent) = base_scene
                        .iter()
                        .find(|entity| entity.visible && entity.id.to_string() == old.id)
                    {
                        removed_wireframes.extend(base_ent.edge_rings());
                    }
                }
            }
        } else {
            for change in &review.changes {
                match change.kind.as_str() {
                    "added" if !added_ids.contains(&change.entity) => {
                        added_ids.push(change.entity.clone());
                    }
                    "removed" if !removed_ids.contains(&change.entity) => {
                        removed_ids.push(change.entity.clone());
                    }
                    "changed" if !modified_ids.contains(&change.entity) => {
                        modified_ids.push(change.entity.clone());
                    }
                    _ => {}
                }
            }
        }

        PendingPatchReview {
            path,
            base_revision: review.base_revision,
            base_digest: review.base_digest.clone(),
            review,
            added_entities,
            modified_entities,
            hidden_sources,
            added_ids,
            removed_ids,
            modified_ids,
            removed_wireframes,
            record_to_entity,
        }
    }
}

pub(crate) fn extract_entity_params(params: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |id: &str| {
        let trimmed = id.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_owned());
        }
    };
    for key in [
        "id",
        "a",
        "b",
        "target",
        "tool",
        "on",
        "entity",
        "definition",
    ] {
        if let Some(value) = params.get(key).and_then(Value::as_str) {
            push_unique(value);
        }
    }
    if let Some(ids) = params.get("ids").and_then(Value::as_array) {
        for item in ids {
            if let Some(value) = item.as_str() {
                push_unique(value);
            }
        }
    }
    out
}

pub(crate) fn bounds(scene: &[SceneEntity]) -> Option<cadio_viewer::Bounds> {
    scene
        .iter()
        .filter(|entity| crate::gpu::drawn(entity))
        .filter_map(SceneEntity::bounds)
        .reduce(cadio_viewer::Bounds::union)
}
