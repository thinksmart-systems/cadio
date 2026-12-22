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

struct BodyTemplate {
    body: Weak<cadio_model::Body>,
    local: SceneEntity,
}

pub(super) struct CachedScene {
    key: u64,
    stale: bool,
    entities: Arc<Vec<Arc<SceneEntity>>>,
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
                    {
                        bodies.insert(
                            feature.id.clone(),
                            DisplaySource {
                                body: Arc::downgrade(placed.body),
                                placement: placed.placement,
                                index,
                            },
                        );
                    }
                } else if let Some(body) = &feature.body {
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
            stale: false,
            entities: scene,
            bodies,
            templates,
        }
    }

    fn unchanged(
        &self,
        id: &str,
        body: &Arc<cadio_model::Body>,
        placement: Placement,
    ) -> Option<&Arc<SceneEntity>> {
        let source = self.bodies.get(id)?;
        (placement == source.placement && Arc::ptr_eq(&source.body.upgrade()?, body))
            .then(|| &self.entities[source.index])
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
) -> SceneEntity {
    let key = Arc::as_ptr(body) as usize;
    let valid = templates
        .get(&key)
        .and_then(|entry| entry.body.upgrade())
        .is_some_and(|live| Arc::ptr_eq(&live, body));
    if !valid {
        let local = display::entity(body, "", true, Placement::default());
        templates.insert(
            key,
            BodyTemplate {
                body: Arc::downgrade(body),
                local,
            },
        );
    }
    if let Some(entry) = templates.get(&key) {
        transform_entity(&entry.local, id, visible, placement)
    } else {
        display::entity(body, id, visible, placement)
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
        let _guard = crate::trace::Guard::new(crate::trace::start(), "scene");
        let key = self.scene_key();
        let mut cache = self.scene_cache.borrow_mut();
        if let Some(cached) = cache.as_ref()
            && !cached.stale
            && cached.key == key
        {
            return Arc::clone(&cached.entities);
        }
        let mut templates = cache
            .as_mut()
            .map(|c| std::mem::take(&mut c.templates))
            .unwrap_or_default();
        let scene = Arc::new(self.build_scene_shared_with_overrides(
            &self.view,
            None,
            cache.as_ref(),
            &mut templates,
        ));
        *cache = Some(CachedScene::new(key, self, Arc::clone(&scene), templates));
        scene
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
        let scene = self.build_scene_shared_with_overrides(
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
        let scene = candidate.build_scene_shared_with_overrides(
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
    ) -> Vec<Arc<SceneEntity>> {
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
        let mut scene: Vec<Arc<SceneEntity>> = features
            .iter()
            .filter_map(|feature| match feature.body.as_ref() {
                _ if feature
                    .occurrence_definition()
                    .is_some_and(|id| instances.contains(id)) =>
                {
                    let placed = super::links::placed_body(self, feature, placement_for)?;
                    let vis = entity_visible(feature);
                    if let Some(previous) = cache.and_then(|scene| {
                        scene.unchanged(&feature.id, placed.body, placed.placement)
                    }) {
                        if previous.visible == vis {
                            return Some(Arc::clone(previous));
                        }
                        let mut entity = (**previous).clone();
                        entity.visible = vis;
                        return Some(Arc::new(entity));
                    }
                    Some(Arc::new(entity_from_template(
                        templates,
                        placed.body,
                        &feature.id,
                        vis,
                        placed.placement,
                    )))
                }
                Some(body) => {
                    let placement = placement_for(feature);
                    let vis = entity_visible(feature);
                    if let Some(previous) =
                        cache.and_then(|scene| scene.unchanged(&feature.id, body, placement))
                    {
                        if previous.visible == vis {
                            return Some(Arc::clone(previous));
                        }
                        let mut entity = (**previous).clone();
                        entity.visible = vis;
                        return Some(Arc::new(entity));
                    }
                    Some(Arc::new(entity_from_template(
                        templates,
                        body,
                        &feature.id,
                        vis,
                        placement,
                    )))
                }
                None if feature.geometry && !instances.contains(feature.id.as_str()) => {
                    placed.next().map(|mut entity| {
                        entity.visible = entity_visible(feature);
                        Arc::new(entity)
                    })
                }
                None => None,
            })
            .collect();
        if view.explode > 0.0 {
            let mut owned: Vec<SceneEntity> = scene.iter().map(|e| (**e).clone()).collect();
            apply_radial_explode(&mut owned, view.explode);
            scene = owned.into_iter().map(Arc::new).collect();
        }
        if let Some(pending) = self.pending.as_ref()
            && let Some(body) = pending.body.as_ref()
        {
            let mut entity = display::entity(body, PENDING_ID, true, Placement::default());
            entity.emphasis = cadio_viewer::Emphasis::Preselected;
            scene.push(Arc::new(entity));
        }
        scene
    }
}
