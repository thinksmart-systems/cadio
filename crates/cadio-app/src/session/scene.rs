//! Assemble scene geometry in the view of the document being edited.
use super::{
    Feature, PENDING_ID, Placement, Session, ViewState, apply_radial_explode, display, fixture,
};

use cadio_viewer::SceneEntity;
use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

use crate::gpu::pathtrace_instancing::{
    IDENTITY_3X4, RtDefinition, RtInstance, RtScene, next_rt_definition_id,
    placement_to_transform_3x4,
};

struct DisplaySource {
    body: Weak<cadio_model::Body>,
    placement: Placement,
    index: usize,
    definition_id: u64,
    local: Arc<SceneEntity>,
}

struct BodyTemplate {
    definition_id: u64,
    body: Weak<cadio_model::Body>,
    local: Arc<SceneEntity>,
}

pub(super) struct CachedScene {
    key: u64,
    stale: bool,
    entities: Arc<Vec<Arc<SceneEntity>>>,
    rt_scene: Arc<RtScene>,
    bodies: BTreeMap<String, DisplaySource>,
    templates: BTreeMap<usize, BodyTemplate>,
}

impl CachedScene {
    pub(super) fn mark_stale(&mut self) {
        self.stale = true;
    }

    fn new(
        key: u64,
        session: &Session,
        scene: Arc<Vec<Arc<SceneEntity>>>,
        rt_scene: Arc<RtScene>,
        templates: BTreeMap<usize, BodyTemplate>,
    ) -> Self {
        let mut bodies = BTreeMap::new();
        // Explode translates the displayed vertices relative to the whole assembly.
        // Only cache source placements before any such translation.
        if session.view.explode == 0.0 {
            let slots: BTreeMap<_, _> = scene
                .iter()
                .enumerate()
                .map(|(i, entity)| (entity.id.as_str().to_owned(), i))
                .collect();
            let features = session.computed_features();
            let instances: std::collections::BTreeSet<_> = features
                .iter()
                .filter(|f| f.occurrence_definition().is_some())
                .map(|f| f.id.as_str())
                .collect();
            for feature in features {
                let Some(&index) = slots.get(&feature.id) else {
                    continue;
                };
                if feature
                    .occurrence_definition()
                    .is_some_and(|id| instances.contains(id))
                {
                    if let Some(placed) =
                        super::links::placed_body(session, feature, |f| f.placement)
                        && let Some(tmpl) = templates.get(&(Arc::as_ptr(placed.body) as usize))
                    {
                        bodies.insert(
                            feature.id.clone(),
                            DisplaySource {
                                body: Arc::downgrade(placed.body),
                                placement: placed.placement,
                                index,
                                definition_id: tmpl.definition_id,
                                local: Arc::clone(&tmpl.local),
                            },
                        );
                    }
                } else if let Some(body) = &feature.body
                    && let Some(tmpl) = templates.get(&(Arc::as_ptr(body) as usize))
                {
                    bodies.insert(
                        feature.id.clone(),
                        DisplaySource {
                            body: Arc::downgrade(body),
                            placement: feature.placement,
                            index,
                            definition_id: tmpl.definition_id,
                            local: Arc::clone(&tmpl.local),
                        },
                    );
                }
            }
        }
        Self {
            key,
            stale: false,
            entities: scene,
            rt_scene,
            bodies,
            templates,
        }
    }

    fn unchanged(
        &self,
        id: &str,
        body: &Arc<cadio_model::Body>,
        placement: Placement,
    ) -> Option<(&Arc<SceneEntity>, u64, &Arc<SceneEntity>)> {
        let source = self.bodies.get(id)?;
        (placement == source.placement && Arc::ptr_eq(&source.body.upgrade()?, body)).then(|| {
            (
                &self.entities[source.index],
                source.definition_id,
                &source.local,
            )
        })
    }
}

/// Apply a rigid [`Placement`] (rotation + translation) to a local-space [`SceneEntity`]
/// without re-tessellating the underlying B-Rep [`cadio_model::Body`].
fn transform_entity(
    local: &SceneEntity,
    id: &str,
    visible: bool,
    placement: Placement,
) -> SceneEntity {
    if placement == Placement::default() {
        let mut entity = local.clone();
        entity.id = cadio_viewer::EntityId::new(id);
        entity.visible = visible;
        return entity;
    }

    let origin = placement.apply(cadio_model::Point3::new(0.0, 0.0, 0.0));
    let ex = placement.apply(cadio_model::Point3::new(1.0, 0.0, 0.0));
    let ey = placement.apply(cadio_model::Point3::new(0.0, 1.0, 0.0));
    let ez = placement.apply(cadio_model::Point3::new(0.0, 0.0, 1.0));
    let (tx, ty, tz) = (origin.x, origin.y, origin.z);
    let (r00, r10, r20) = (ex.x - tx, ex.y - ty, ex.z - tz);
    let (r01, r11, r21) = (ey.x - tx, ey.y - ty, ey.z - tz);
    let (r02, r12, r22) = (ez.x - tx, ez.y - ty, ez.z - tz);

    let place = |p: cadio_viewer::Vec3| -> cadio_viewer::Vec3 {
        let (x, y, z) = (f64::from(p.x), f64::from(p.y), f64::from(p.z));
        cadio_viewer::Vec3::new(
            (r00 * x + r01 * y + r02 * z + tx) as f32,
            (r10 * x + r11 * y + r12 * z + ty) as f32,
            (r20 * x + r21 * y + r22 * z + tz) as f32,
        )
    };
    let turn = |d: cadio_viewer::Vec3| -> cadio_viewer::Vec3 {
        let (x, y, z) = (f64::from(d.x), f64::from(d.y), f64::from(d.z));
        cadio_viewer::Vec3::new(
            (r00 * x + r01 * y + r02 * z) as f32,
            (r10 * x + r11 * y + r12 * z) as f32,
            (r20 * x + r21 * y + r22 * z) as f32,
        )
        .normalize()
        .unwrap_or(d)
    };

    let faces = local
        .faces
        .iter()
        .map(|ring| ring.iter().map(|&p| place(p)).collect())
        .collect();
    let face_normals = local.face_normals.iter().map(|&n| turn(n)).collect();
    let face_axes = local
        .face_axes
        .iter()
        .map(|axis| axis.map(|(o, a)| (place(o), turn(a))))
        .collect();
    let edges = local
        .edges
        .iter()
        .map(|curve| match *curve {
            cadio_viewer::SceneCurve::Line { from, to } => cadio_viewer::SceneCurve::Line {
                from: place(from),
                to: place(to),
            },
            cadio_viewer::SceneCurve::Arc {
                centre,
                normal,
                radius,
                start,
                span,
            } => cadio_viewer::SceneCurve::Arc {
                centre: place(centre),
                normal: turn(normal),
                radius,
                start,
                span,
            },
            cadio_viewer::SceneCurve::Ellipse {
                centre,
                normal,
                x_axis,
                major,
                minor,
                start,
                span,
            } => cadio_viewer::SceneCurve::Ellipse {
                centre: place(centre),
                normal: turn(normal),
                x_axis: turn(x_axis),
                major,
                minor,
                start,
                span,
            },
        })
        .collect();
    let bands = local
        .bands
        .iter()
        .map(|band| cadio_viewer::SceneBand {
            low: place(band.low),
            high: place(band.high),
            normal: turn(band.normal),
            ..*band
        })
        .collect();

    SceneEntity {
        id: cadio_viewer::EntityId::new(id),
        visible,
        emphasis: local.emphasis,
        closed: local.closed,
        faces,
        face_owners: local.face_owners.clone(),
        face_normals,
        face_axes,
        edges,
        bands,
        band_owners: local.band_owners.clone(),
        edge_owners: local.edge_owners.clone(),
    }
}

fn entity_from_template(
    templates: &mut BTreeMap<usize, BodyTemplate>,
    body: &Arc<cadio_model::Body>,
    id: &str,
    visible: bool,
    placement: Placement,
) -> (SceneEntity, u64, Arc<SceneEntity>) {
    let key = Arc::as_ptr(body) as usize;
    let valid = templates
        .get(&key)
        .and_then(|entry| entry.body.upgrade())
        .is_some_and(|live| Arc::ptr_eq(&live, body));
    if !valid {
        let local = Arc::new(display::entity(body, "", true, Placement::default()));
        templates.insert(
            key,
            BodyTemplate {
                definition_id: next_rt_definition_id(),
                body: Arc::downgrade(body),
                local,
            },
        );
    }
    if let Some(entry) = templates.get(&key) {
        (
            transform_entity(&entry.local, id, visible, placement),
            entry.definition_id,
            Arc::clone(&entry.local),
        )
    } else {
        let entity = display::entity(body, id, visible, placement);
        let fallback = Arc::new(entity.clone());
        (entity, next_rt_definition_id(), fallback)
    }
}

struct RtSourceRecord {
    entity_id: String,
    visible: bool,
    definition_id: u64,
    local: Arc<SceneEntity>,
    placement: Placement,
}

fn assemble_rt_scene(records: &[RtSourceRecord], explode_deltas: &[[f32; 3]]) -> RtScene {
    let mut definitions: Vec<RtDefinition> = Vec::new();
    let mut def_slots: BTreeMap<u64, usize> = BTreeMap::new();
    let mut instances: Vec<RtInstance> = Vec::new();
    let mut visible_idx: u32 = 0;

    for (idx, rec) in records.iter().enumerate() {
        if !rec.visible {
            continue;
        }
        visible_idx = visible_idx.saturating_add(1);
        let def_idx = match def_slots.get(&rec.definition_id) {
            Some(&slot) => slot,
            None => {
                let slot = definitions.len();
                definitions.push(RtDefinition {
                    definition_id: rec.definition_id,
                    local: Arc::clone(&rec.local),
                });
                def_slots.insert(rec.definition_id, slot);
                slot
            }
        };
        let extra = explode_deltas.get(idx).copied().unwrap_or([0.0; 3]);
        let transform = placement_to_transform_3x4(rec.placement, extra);
        instances.push(RtInstance {
            entity_id: rec.entity_id.clone(),
            body_id: visible_idx,
            definition_index: def_idx,
            transform,
        });
    }
    RtScene {
        definitions,
        instances,
    }
}

impl Session {
    /// The geometry the document shows: its bodies, plus the feature being
    /// built while there is one. The preview is not in the document, so this is
    /// the only place it enters the picture.
    pub fn scene(&self) -> Vec<SceneEntity> {
        self.scene_shared()
            .iter()
            .map(|entity| (**entity).clone())
            .collect()
    }

    /// Zero-copy shared scene snapshot: unchanged static entities reuse their `Arc<SceneEntity>`
    /// across motion frames without cloning tens of thousands of face rings.
    pub fn scene_shared(&self) -> Arc<Vec<Arc<SceneEntity>>> {
        self.scene_with_rt_shared().0
    }

    /// Two-level per-definition instanced Studio RT scene snapshot sharing unique `Arc<Body>`
    /// display definitions across placed occurrences for sub-millisecond TLAS updates.
    pub fn rt_scene_shared(&self) -> Arc<RtScene> {
        self.scene_with_rt_shared().1
    }

    /// The ID pass and the tracer must use the same visible occurrences and transforms.
    /// Freeze both views of the scene under a single cache lookup.
    pub(crate) fn scene_with_rt_shared(&self) -> (Arc<Vec<Arc<SceneEntity>>>, Arc<RtScene>) {
        let _guard = crate::trace::Guard::new(crate::trace::start(), "scene");
        let key = self.scene_key();
        let mut cache = self.scene_cache.borrow_mut();
        if let Some(cached) = cache.as_ref()
            && !cached.stale
            && cached.key == key
        {
            return (Arc::clone(&cached.entities), Arc::clone(&cached.rt_scene));
        }
        let mut templates = cache
            .as_mut()
            .map(|c| std::mem::take(&mut c.templates))
            .unwrap_or_default();
        let (entities, rt_scene) = self.build_scene_shared_with_overrides(
            &self.view,
            None,
            cache.as_ref(),
            &mut templates,
        );
        let scene = Arc::new(entities);
        let rt_scene = Arc::new(rt_scene);
        *cache = Some(CachedScene::new(
            key,
            self,
            Arc::clone(&scene),
            Arc::clone(&rt_scene),
            templates,
        ));
        (scene, rt_scene)
    }

    /// Build a read-only scene snapshot with temporary per-entity placement overrides (used by
    /// live single-joint DOF drag previews without mutating `Session`).
    pub fn scene_with_placement_overrides(
        &self,
        overrides: &BTreeMap<String, Placement>,
    ) -> Vec<SceneEntity> {
        let mut cache = self.scene_cache.borrow_mut();
        let mut templates = cache
            .as_mut()
            .map(|c| std::mem::take(&mut c.templates))
            .unwrap_or_default();
        let (scene, _) = self.build_scene_shared_with_overrides(
            &self.view,
            Some(overrides),
            cache.as_ref(),
            &mut templates,
        );
        if let Some(cached) = cache.as_mut() {
            cached.templates = templates;
        }
        scene.into_iter().map(|e| (*e).clone()).collect()
    }

    /// A preview owns the candidate geometry. The open tab owns the view.
    pub(crate) fn preview_scene(&self, candidate: &Self) -> Vec<SceneEntity> {
        let mut cache = self.scene_cache.borrow_mut();
        let mut templates = cache
            .as_mut()
            .map(|c| std::mem::take(&mut c.templates))
            .unwrap_or_default();
        let (scene, _) = candidate.build_scene_shared_with_overrides(
            &self.view,
            None,
            cache.as_ref(),
            &mut templates,
        );
        if let Some(cached) = cache.as_mut() {
            cached.templates = templates;
        }
        scene.into_iter().map(|e| (*e).clone()).collect()
    }

    fn build_scene_shared_with_overrides(
        &self,
        view: &ViewState,
        overrides: Option<&BTreeMap<String, Placement>>,
        cache: Option<&CachedScene>,
        templates: &mut BTreeMap<usize, BodyTemplate>,
    ) -> (Vec<Arc<SceneEntity>>, RtScene) {
        templates.retain(|_, entry| entry.body.strong_count() > 0);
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
        let mut scene: Vec<Arc<SceneEntity>> = Vec::with_capacity(features.len());
        let mut rt_records: Vec<RtSourceRecord> = Vec::with_capacity(features.len());
        for feature in features {
            match feature.body.as_ref() {
                _ if feature
                    .occurrence_definition()
                    .is_some_and(|id| instances.contains(id)) =>
                {
                    let Some(placed_body) = super::links::placed_body(self, feature, placement_for)
                    else {
                        continue;
                    };
                    let vis = entity_visible(feature);
                    if let Some((previous, def_id, local)) = cache.and_then(|scene| {
                        scene.unchanged(&feature.id, placed_body.body, placed_body.placement)
                    }) {
                        let entity = if previous.visible == vis {
                            Arc::clone(previous)
                        } else {
                            let mut cloned = (**previous).clone();
                            cloned.visible = vis;
                            Arc::new(cloned)
                        };
                        scene.push(entity);
                        rt_records.push(RtSourceRecord {
                            entity_id: feature.id.clone(),
                            visible: vis,
                            definition_id: def_id,
                            local: Arc::clone(local),
                            placement: placed_body.placement,
                        });
                    } else {
                        let (entity, def_id, local) = entity_from_template(
                            templates,
                            placed_body.body,
                            &feature.id,
                            vis,
                            placed_body.placement,
                        );
                        scene.push(Arc::new(entity));
                        rt_records.push(RtSourceRecord {
                            entity_id: feature.id.clone(),
                            visible: vis,
                            definition_id: def_id,
                            local,
                            placement: placed_body.placement,
                        });
                    }
                }
                Some(body) => {
                    let placement = placement_for(feature);
                    let vis = entity_visible(feature);
                    if let Some((previous, def_id, local)) =
                        cache.and_then(|scene| scene.unchanged(&feature.id, body, placement))
                    {
                        let entity = if previous.visible == vis {
                            Arc::clone(previous)
                        } else {
                            let mut cloned = (**previous).clone();
                            cloned.visible = vis;
                            Arc::new(cloned)
                        };
                        scene.push(entity);
                        rt_records.push(RtSourceRecord {
                            entity_id: feature.id.clone(),
                            visible: vis,
                            definition_id: def_id,
                            local: Arc::clone(local),
                            placement,
                        });
                    } else {
                        let (entity, def_id, local) =
                            entity_from_template(templates, body, &feature.id, vis, placement);
                        scene.push(Arc::new(entity));
                        rt_records.push(RtSourceRecord {
                            entity_id: feature.id.clone(),
                            visible: vis,
                            definition_id: def_id,
                            local,
                            placement,
                        });
                    }
                }
                None if feature.geometry && !instances.contains(feature.id.as_str()) => {
                    if let Some(mut entity) = placed.next() {
                        let vis = entity_visible(feature);
                        entity.visible = vis;
                        let arc = Arc::new(entity);
                        scene.push(Arc::clone(&arc));
                        rt_records.push(RtSourceRecord {
                            entity_id: feature.id.clone(),
                            visible: vis,
                            definition_id: next_rt_definition_id(),
                            local: arc,
                            placement: Placement::default(),
                        });
                    }
                }
                None => {}
            }
        }
        let mut explode_deltas = Vec::new();
        if view.explode > 0.0 {
            let mut owned: Vec<SceneEntity> = scene.iter().map(|e| (**e).clone()).collect();
            let before_centers: Vec<Option<cadio_viewer::Vec3>> = owned
                .iter()
                .map(|e| e.bounds().map(|b| b.center()))
                .collect();
            apply_radial_explode(&mut owned, view.explode);
            explode_deltas.reserve(owned.len());
            for (entity, before) in owned.iter().zip(before_centers) {
                let delta = match (before, entity.bounds().map(|b| b.center())) {
                    (Some(a), Some(b)) => [b.x - a.x, b.y - a.y, b.z - a.z],
                    _ => [0.0; 3],
                };
                explode_deltas.push(delta);
            }
            scene = owned.into_iter().map(Arc::new).collect();
        }
        let mut rt_scene = assemble_rt_scene(&rt_records, &explode_deltas);
        if let Some(pending) = self.pending.as_ref()
            && let Some(body) = pending.body.as_ref()
        {
            let mut entity = display::entity(body, PENDING_ID, true, Placement::default());
            entity.emphasis = cadio_viewer::Emphasis::Preselected;
            let arc = Arc::new(entity);
            scene.push(Arc::clone(&arc));
            let def_idx = rt_scene.definitions.len();
            rt_scene.definitions.push(RtDefinition {
                definition_id: next_rt_definition_id(),
                local: arc,
            });
            let body_id = (rt_scene.instances.len() as u32).saturating_add(1);
            rt_scene.instances.push(RtInstance {
                entity_id: PENDING_ID.to_owned(),
                body_id,
                definition_index: def_idx,
                transform: IDENTITY_3X4,
            });
        }
        (scene, rt_scene)
    }
}
