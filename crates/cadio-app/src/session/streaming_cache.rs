//! Out-of-core streaming mesh cache and hierarchical spatial BVH manager for [`Session`].
//!
//! Bridges `cadio_viewer::streaming::{DiskMeshCache, StreamingBvh}` with live assembly sessions so
//! 10,000+ occurrence scenes stay strictly within a bounded LRU resident memory budget while
//! maintaining 100% frustum parity (zero false negatives) and exact global world-AABB parity.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use cadio_viewer::instancing::{
    DefinitionId, DefinitionMesh, DefinitionMeshBank, InstanceRecord, InstancedScene, LodTier,
    emphasis_to_flags, normal_matrix_from_model, transform_bounds,
};
use cadio_viewer::streaming::{
    BvhOccurrence, CacheError, ContentDigest, DiskMeshCache, DiskMeshCacheStats, FrustumPlanes,
    LodPolicy, MeshCacheKey, StreamingBvh, VisibleOccurrence, hash_scene_entity,
    mesh_resident_bytes,
};
use cadio_viewer::{Bounds, CameraState, Emphasis, EntityId, SceneEntity, Vec3, Viewport};

use super::display_instancing::placement_to_model_matrix;
use super::{Feature, Placement, Session, display, links};

/// Default resident definition-mesh cache budget (32 MiB) when callers do not supply a custom cap.
pub const DEFAULT_STREAMING_BUDGET_BYTES: usize = 32 * 1024 * 1024;

struct LocalDefinitionTemplate {
    entity: Arc<SceneEntity>,
    bounds: Bounds,
    /// Content digest per [`LodTier`] computed deterministically from the local B-Rep entity.
    digests: BTreeMap<LodTier, ContentDigest>,
}

/// One streamed viewport frame produced by [`StreamingSessionCache::stream_frame`].
#[derive(Clone, Debug)]
pub struct StreamedFrame {
    pub visible_occurrences: Vec<VisibleOccurrence>,
    pub scene: InstancedScene,
    pub cache_stats: DiskMeshCacheStats,
    pub bvh_nodes_visited: usize,
    pub bvh_subtrees_culled: usize,
    pub total_occurrences: usize,
    pub world_bounds: Option<Bounds>,
    /// Equivalent RAM bytes if every placed occurrence eagerly expanded its own display mesh.
    pub eager_expansion_bytes: usize,
    /// `cache_stats.peak_resident_bytes / eager_expansion_bytes`.
    pub peak_resident_ratio: f64,
}

/// Pure-safe-Rust out-of-core assembly streaming coordinator for [`Session`].
pub struct StreamingSessionCache {
    disk_cache: DiskMeshCache,
    indexed_revision: Option<u64>,
    bvh: StreamingBvh,
    templates: BTreeMap<DefinitionId, LocalDefinitionTemplate>,
    occurrence_emphasis: Vec<u32>,
    eager_expansion_bytes: usize,
}

impl StreamingSessionCache {
    /// Initialize a streaming cache backed by `cache_dir` enforcing `max_resident_bytes`.
    pub fn new(
        cache_dir: impl Into<PathBuf>,
        max_resident_bytes: usize,
    ) -> Result<Self, CacheError> {
        let disk_cache = DiskMeshCache::new(cache_dir, max_resident_bytes)?;
        Ok(Self {
            disk_cache,
            indexed_revision: None,
            bvh: StreamingBvh::default(),
            templates: BTreeMap::new(),
            occurrence_emphasis: Vec::new(),
            eager_expansion_bytes: 0,
        })
    }

    /// Mutable handle to the underlying [`DiskMeshCache`] (for telemetry, eviction, or testing).
    pub fn disk_cache_mut(&mut self) -> &mut DiskMeshCache {
        &mut self.disk_cache
    }

    /// Read-only handle to the underlying [`DiskMeshCache`].
    pub fn disk_cache(&self) -> &DiskMeshCache {
        &self.disk_cache
    }

    /// Read-only handle to the indexed spatial [`StreamingBvh`].
    pub fn bvh(&self) -> &StreamingBvh {
        &self.bvh
    }

    /// Computed eager-expansion mesh byte baseline across all indexed occurrences.
    pub fn eager_expansion_bytes(&self) -> usize {
        self.eager_expansion_bytes
    }

    /// Content digest for `(definition_id, lod)` if indexed.
    pub fn digest_for(&self, definition_id: &DefinitionId, lod: LodTier) -> Option<ContentDigest> {
        self.templates
            .get(definition_id)
            .and_then(|tpl| tpl.digests.get(&lod).copied())
    }

    /// Synchronize the spatial BVH and unique local definition templates with `session`.
    ///
    /// Re-indexes only when `session.revision()` advances, converting each unique definition body
    /// once regardless of occurrence count (10,000+ occurrences over 40 definitions builds 40 templates).
    pub fn sync_session(&mut self, session: &Session, camera: &CameraState, viewport: Viewport) {
        let rev = session.revision();
        if self.indexed_revision == Some(rev) {
            return;
        }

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

        let mut templates: BTreeMap<DefinitionId, LocalDefinitionTemplate> = BTreeMap::new();
        let mut def_eager_bytes: BTreeMap<DefinitionId, usize> = BTreeMap::new();
        let mut occurrences = Vec::new();
        let mut emphasis_vec = Vec::new();
        let mut eager_total = 0usize;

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

            let template = templates.entry(def_id.clone()).or_insert_with(|| {
                let local = Arc::new(display::entity(body, "", true, Placement::default()));
                let bounds = local
                    .bounds()
                    .unwrap_or_else(|| Bounds::new(Vec3::ZERO, Vec3::ZERO));
                let mut digests = BTreeMap::new();
                for tier in [LodTier::Coarse, LodTier::Medium, LodTier::Fine] {
                    digests.insert(tier, hash_scene_entity(&def_id, tier, &local));
                }
                LocalDefinitionTemplate {
                    entity: local,
                    bounds,
                    digests,
                }
            });

            // Measure each unique definition's Medium-LOD mesh footprint once to compute exact
            // eager-expansion memory baseline across all occurrences.
            let per_occ_bytes = *def_eager_bytes.entry(def_id.clone()).or_insert_with(|| {
                let sample = DefinitionMesh::from_local_entity(
                    def_id.clone(),
                    LodTier::Medium,
                    &template.entity,
                    camera,
                    viewport,
                );
                mesh_resident_bytes(&sample)
            });
            eager_total = eager_total.saturating_add(per_occ_bytes);

            let model_mat = placement_to_model_matrix(placement);
            let world_bounds = transform_bounds(template.bounds, model_mat);
            let occ_idx = occurrences.len();
            occurrences.push(BvhOccurrence {
                occurrence_index: occ_idx,
                entity_id: EntityId::new(&feature.id),
                definition_id: def_id,
                local_bounds: template.bounds,
                world_bounds,
                model_mat,
            });
            let emp = if selected_ids.contains(&feature.id) {
                Emphasis::Selected
            } else {
                Emphasis::Normal
            };
            emphasis_vec.push(emphasis_to_flags(emp));
        }

        self.bvh = StreamingBvh::build(occurrences);
        self.templates = templates;
        self.occurrence_emphasis = emphasis_vec;
        self.eager_expansion_bytes = eager_total;
        self.indexed_revision = Some(rev);
    }

    /// Execute frustum + screen-size LOD culling on the spatial BVH, demand-page active
    /// `(DefinitionId, LodTier)` meshes through [`DiskMeshCache`] under its LRU budget, and return
    /// a compact [`StreamedFrame`] ready for GPU instanced upload.
    pub fn stream_frame(
        &mut self,
        session: &Session,
        camera: &CameraState,
        viewport: Viewport,
        lod_policy: LodPolicy,
    ) -> Result<StreamedFrame, CacheError> {
        self.sync_session(session, camera, viewport);
        self.disk_cache.unpin_all();

        let query = match FrustumPlanes::from_camera(camera, viewport) {
            Some(frustum) => self
                .bvh
                .visible_occurrences(&frustum, camera, viewport, lod_policy),
            None => self.bvh.query_camera(camera, viewport, lod_policy),
        };

        // Determine the unique `(DefinitionId, LodTier)` meshes required by visible occurrences.
        let mut needed: BTreeSet<(DefinitionId, LodTier)> = BTreeSet::new();
        for vis in &query.visible {
            needed.insert((vis.definition_id.clone(), vis.lod));
        }

        let mut bank = DefinitionMeshBank::new();
        for (def_id, lod) in needed {
            let Some(template) = self.templates.get(&def_id) else {
                continue;
            };
            let digest = template
                .digests
                .get(&lod)
                .copied()
                .unwrap_or_else(|| hash_scene_entity(&def_id, lod, &template.entity));
            let key = MeshCacheKey::new(def_id.clone(), digest, lod);
            let entity_arc = Arc::clone(&template.entity);
            let mesh_cloned = {
                let mesh = self.disk_cache.get_or_load(&key, || {
                    DefinitionMesh::from_local_entity(
                        def_id.clone(),
                        lod,
                        &entity_arc,
                        camera,
                        viewport,
                    )
                })?;
                mesh.clone()
            };
            bank.insert(mesh_cloned);
        }

        let occs = self.bvh.occurrences();
        let mut instances = Vec::with_capacity(query.visible.len());
        for vis in &query.visible {
            let occ = &occs[vis.occurrence_index];
            let emphasis_flags = self
                .occurrence_emphasis
                .get(vis.occurrence_index)
                .copied()
                .unwrap_or(0);
            instances.push(InstanceRecord {
                entity_id: occ.entity_id.clone(),
                definition_id: occ.definition_id.clone(),
                lod: vis.lod,
                model_mat: occ.model_mat,
                normal_mat: normal_matrix_from_model(occ.model_mat),
                occurrence_id: occ.occurrence_index as u32,
                emphasis_flags,
                color_tint: [1.0, 1.0, 1.0, 1.0],
            });
        }

        let cache_stats = self.disk_cache.stats();
        let peak_resident_ratio = if self.eager_expansion_bytes > 0 {
            cache_stats.peak_resident_bytes as f64 / self.eager_expansion_bytes as f64
        } else {
            0.0
        };

        Ok(StreamedFrame {
            visible_occurrences: query.visible,
            scene: InstancedScene::new(bank, instances),
            cache_stats,
            bvh_nodes_visited: query.nodes_visited,
            bvh_subtrees_culled: query.subtrees_culled,
            total_occurrences: query.total_occurrences,
            world_bounds: self.bvh.world_bounds(),
            eager_expansion_bytes: self.eager_expansion_bytes,
            peak_resident_ratio,
        })
    }
}
