//! Out-of-core streaming mesh cache and hierarchical spatial BVH manager for [`Session`].
//!
//! Bridges `cadio_viewer::streaming::{DiskMeshCache, StreamingBvh}` with live assembly sessions so
//! 10,000+ occurrence scenes stay strictly within a bounded LRU resident memory budget across BOTH
//! the resident [`DiskMeshCache`] AND the frame-owned [`DefinitionMeshBank`], while maintaining
//! 100% frustum parity (zero false negatives), exact global world-AABB parity, and immediate
//! reactivity to `ViewState` isolation and selection changes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use cadio_viewer::instancing::{
    DefinitionId, DefinitionMesh, DefinitionMeshBank, InstanceRecord, InstancedScene,
    LocalEdgeSegment, LocalFaceVertex, LodTier, emphasis_to_flags, normal_matrix_from_model,
    transform_bounds,
};
use cadio_viewer::streaming::{
    BvhOccurrence, CacheError, ContentDigest, DiskMeshCache, DiskMeshCacheStats, FrustumPlanes,
    LodPolicy, MeshCacheKey, StreamingBvh, VisibleOccurrence, hash_scene_entity,
    mesh_resident_bytes,
};
use cadio_viewer::{Bounds, CameraState, Emphasis, EntityId, Vec3, Viewport};

use super::display_instancing::placement_to_model_matrix;
use super::{Feature, Placement, Session, display, links};

/// Default total resident mesh memory budget (32 MiB across cache + active frame bank).
pub const DEFAULT_STREAMING_BUDGET_BYTES: usize = 32 * 1024 * 1024;

/// Active occurrence count at or above which live [`Session`] bounds, picking, and capture
/// automatically route through [`StreamingSessionCache`] instead of eager `SceneEntity` expansion.
pub const LARGE_ASSEMBLY_STREAMING_THRESHOLD: usize = 1_000;

#[cfg(not(target_arch = "wasm32"))]
static NEXT_LIVE_CACHE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Live session-owned streaming cache state (automatically cleans up its temp cache directory).
pub(super) struct SessionStreamingState {
    pub(super) cache: StreamingSessionCache,
    owned_temp_dir: Option<PathBuf>,
}

impl Drop for SessionStreamingState {
    fn drop(&mut self) {
        if let Some(dir) = self.owned_temp_dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Telemetry snapshot of a live [`Session`]'s active [`StreamingSessionCache`].
#[derive(Clone, Debug, PartialEq)]
pub struct LiveStreamingSnapshot {
    pub max_resident_bytes: usize,
    pub resident_bytes: usize,
    pub peak_total_retained_bytes: usize,
    pub eager_expansion_bytes: usize,
    pub total_occurrences: usize,
    pub world_bounds: Option<Bounds>,
}

struct LocalDefinitionTemplate {
    /// Lightweight feature ID in `Session` used to materialize local display geometry transiently
    /// on demand during a RAM+disk cache miss (zero `SceneEntity` triangle vectors retained!).
    source_feature_id: String,
    bounds: Bounds,
    closed: bool,
    /// Base content digest per [`LodTier`] computed deterministically from the local B-Rep entity.
    digests: BTreeMap<LodTier, ContentDigest>,
    /// Last active content digest stored on disk per [`LodTier`] (incorporating resolution bucket
    /// for projection-driven [`LodTier::Fine`] meshes).
    active_digests: BTreeMap<LodTier, ContentDigest>,
    /// Medium-LOD mesh footprint measured once during indexing for eager-RAM baseline & budget hints.
    medium_bytes: usize,
    /// Cached exact resident byte footprint per `(LodTier, resolution_bucket_px)` once observed.
    known_lod_bytes: BTreeMap<(LodTier, u32), usize>,
}

/// One streamed viewport frame produced by [`StreamingSessionCache::stream_frame`].
#[derive(Clone, Debug)]
pub struct StreamedFrame {
    pub visible_occurrences: Vec<VisibleOccurrence>,
    pub scene: InstancedScene,
    pub cache_stats: DiskMeshCacheStats,
    /// Exact RAM bytes retained inside `scene.bank` (all frame-owned mesh buffers).
    pub frame_retained_bytes: usize,
    /// Combined live mesh RAM retained simultaneously (`cache_stats.resident_bytes + frame_retained_bytes`).
    pub total_retained_bytes: usize,
    /// High-water mark of `total_retained_bytes` across all streamed frames.
    pub peak_total_retained_bytes: usize,
    /// Number of visible definitions downgraded to a coarser LOD tier to stay within budget.
    pub downgraded_definition_count: usize,
    /// Number of visible definitions served via a compact 12-triangle AABB proxy to stay within budget.
    pub proxy_definition_count: usize,
    /// Number of visible definitions deferred when even minimal proxies exceed a microscopic budget.
    pub deferred_definition_count: usize,
    pub bvh_nodes_visited: usize,
    pub bvh_subtrees_culled: usize,
    pub total_occurrences: usize,
    pub world_bounds: Option<Bounds>,
    /// Equivalent RAM bytes if every placed occurrence eagerly expanded its own display mesh.
    pub eager_expansion_bytes: usize,
    /// Honest ratio `peak_total_retained_bytes / eager_expansion_bytes` (cache + frame bank combined).
    pub peak_resident_ratio: f64,
}

/// Pure-safe-Rust out-of-core assembly streaming coordinator for [`Session`].
pub struct StreamingSessionCache {
    disk_cache: DiskMeshCache,
    max_total_budget_bytes: usize,
    cache_budget_bytes: usize,
    frame_budget_bytes: usize,
    peak_total_retained_bytes: usize,
    indexed_revision: Option<u64>,
    indexed_rollback: usize,
    indexed_isolated: Option<String>,
    bvh: StreamingBvh,
    templates: BTreeMap<DefinitionId, LocalDefinitionTemplate>,
    occurrence_emphasis: Vec<u32>,
    eager_expansion_bytes: usize,
}

impl StreamingSessionCache {
    /// Initialize a streaming cache backed by `cache_dir` enforcing `max_resident_bytes` across
    /// the combined resident [`DiskMeshCache`] and frame-owned [`DefinitionMeshBank`].
    pub fn new(
        cache_dir: impl Into<PathBuf>,
        max_resident_bytes: usize,
    ) -> Result<Self, CacheError> {
        if max_resident_bytes == 0 {
            return Err(CacheError::InvalidBudget);
        }
        // Split total budget cleanly between persistent LRU cache and active frame working set so
        // simultaneous live mesh allocations (`cache_resident_bytes + frame_retained_bytes`) stay
        // strictly <= `max_resident_bytes`.
        let cache_budget_bytes = (max_resident_bytes / 2).max(1);
        let frame_budget_bytes = max_resident_bytes.saturating_sub(cache_budget_bytes).max(1);
        let disk_cache = DiskMeshCache::new(cache_dir, cache_budget_bytes)?;
        Ok(Self {
            disk_cache,
            max_total_budget_bytes: max_resident_bytes,
            cache_budget_bytes,
            frame_budget_bytes,
            peak_total_retained_bytes: 0,
            indexed_revision: None,
            indexed_rollback: 0,
            indexed_isolated: None,
            bvh: StreamingBvh::default(),
            templates: BTreeMap::new(),
            occurrence_emphasis: Vec::new(),
            eager_expansion_bytes: 0,
        })
    }

    /// Configured combined resident memory budget (cache + active frame working set).
    pub fn max_resident_bytes(&self) -> usize {
        self.max_total_budget_bytes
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

    /// Peak combined resident bytes (LRU disk cache + active frame bank) observed so far.
    pub fn peak_total_retained_bytes(&self) -> usize {
        self.peak_total_retained_bytes
    }

    /// Mark indexed BVH & template metadata stale while preserving content-addressed disk entries.
    pub fn invalidate(&mut self) {
        self.indexed_revision = None;
    }

    /// Active content digest for `(definition_id, lod)` if indexed (incorporating the most recent
    /// resolution bucket for projection-driven [`LodTier::Fine`] meshes).
    pub fn digest_for(&self, definition_id: &DefinitionId, lod: LodTier) -> Option<ContentDigest> {
        self.templates.get(definition_id).and_then(|tpl| {
            tpl.active_digests
                .get(&lod)
                .or_else(|| tpl.digests.get(&lod))
                .copied()
        })
    }

    /// Synchronize the spatial BVH and unique local definition templates with `session`.
    ///
    /// Rebuilds templates only when `session.revision()` advances, rebuilds the spatial BVH when
    /// either `session.revision()` OR `ViewState::isolated()` changes (e.g. `ui.isolate` /
    /// `ui.unisolate`), and refreshes selection emphasis on every call.
    pub fn sync_session(&mut self, session: &Session, camera: &CameraState, viewport: Viewport) {
        let rev = session.revision();
        let current_isolated = session
            .view()
            .isolated()
            .filter(|id| session.document_feature(id).is_some())
            .map(str::to_owned);
        let rev_changed =
            self.indexed_revision != Some(rev) || self.indexed_rollback != session.rollback();
        let iso_changed = self.indexed_isolated != current_isolated;

        if rev_changed || iso_changed {
            let features = session.computed_features();
            let instance_ids: BTreeSet<&str> = features
                .iter()
                .filter(|f| f.occurrence_definition().is_some())
                .map(|f| f.id.as_str())
                .collect();
            let isolated_ref = current_isolated.as_deref();
            let entity_visible = |feature: &Feature| -> bool {
                match isolated_ref {
                    Some(target) => !feature.suppressed && feature.id == target,
                    None => !feature.suppressed && !feature.hidden,
                }
            };

            if rev_changed {
                self.templates.clear();
            }

            let mut occurrences = Vec::new();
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

                let template = self.templates.entry(def_id.clone()).or_insert_with(|| {
                    // Build local display geometry transiently to compute bounds, digests, and
                    // baseline Medium byte footprint, then drop immediately so `templates` retains
                    // zero off-screen triangle buffers!
                    let local = display::entity(body, "", true, Placement::default());
                    let bounds = local
                        .bounds()
                        .unwrap_or_else(|| Bounds::new(Vec3::ZERO, Vec3::ZERO));
                    let mut digests = BTreeMap::new();
                    for tier in [LodTier::Coarse, LodTier::Medium, LodTier::Fine] {
                        digests.insert(tier, hash_scene_entity(&def_id, tier, &local));
                    }
                    let sample = DefinitionMesh::from_local_entity(
                        def_id.clone(),
                        LodTier::Medium,
                        &local,
                        camera,
                        viewport,
                    );
                    let medium_bytes = mesh_resident_bytes(&sample);
                    let mut known_lod_bytes = BTreeMap::new();
                    known_lod_bytes.insert((LodTier::Medium, 0), medium_bytes);
                    LocalDefinitionTemplate {
                        source_feature_id: feature.id.clone(),
                        closed: local.closed,
                        bounds,
                        active_digests: digests.clone(),
                        digests,
                        medium_bytes,
                        known_lod_bytes,
                    }
                });

                eager_total = eager_total.saturating_add(template.medium_bytes);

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
            }

            self.bvh = StreamingBvh::build(occurrences);
            self.eager_expansion_bytes = eager_total;
            self.indexed_revision = Some(rev);
            self.indexed_rollback = session.rollback();
            self.indexed_isolated = current_isolated;
        }

        // Always refresh per-occurrence selection emphasis from live ViewState without requiring
        // a document revision bump!
        let selected_ids: BTreeSet<&str> = session
            .view()
            .selection()
            .picks()
            .iter()
            .map(|pick| pick.entity.as_str())
            .collect();
        self.occurrence_emphasis.clear();
        self.occurrence_emphasis
            .reserve(self.bvh.occurrences().len());
        for occ in self.bvh.occurrences() {
            let emp = if selected_ids.contains(occ.entity_id.as_str()) {
                Emphasis::Selected
            } else {
                Emphasis::Normal
            };
            self.occurrence_emphasis.push(emphasis_to_flags(emp));
        }
    }

    /// Execute frustum + screen-size LOD culling on the spatial BVH, demand-page active
    /// `(DefinitionId, LodTier)` meshes through [`DiskMeshCache`] while strictly bounding BOTH
    /// cache and frame-owned [`DefinitionMeshBank`] memory under `max_resident_bytes`, and return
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

        // Group visible occurrences by DefinitionId, preserving the highest requested LOD and
        // screen-space diameter so budget-constrained downgrades prioritize foreground parts first.
        let mut def_requests: BTreeMap<DefinitionId, (LodTier, f32)> = BTreeMap::new();
        for vis in &query.visible {
            def_requests
                .entry(vis.definition_id.clone())
                .and_modify(|(lod, px)| {
                    if vis.lod > *lod {
                        *lod = vis.lod;
                    }
                    if vis.projected_diameter_px > *px {
                        *px = vis.projected_diameter_px;
                    }
                })
                .or_insert((vis.lod, vis.projected_diameter_px));
        }

        let mut prioritized: Vec<(DefinitionId, LodTier, f32)> = def_requests
            .into_iter()
            .map(|(def_id, (lod, px))| (def_id, lod, px))
            .collect();
        prioritized.sort_by(|a, b| {
            b.2.total_cmp(&a.2)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.0.cmp(&b.0))
        });

        let mut bank = DefinitionMeshBank::new();
        let mut resolved_lods: BTreeMap<DefinitionId, LodTier> = BTreeMap::new();
        let mut frame_retained_bytes = 0usize;
        let mut downgraded_definition_count = 0usize;
        let mut proxy_definition_count = 0usize;
        let mut deferred_definition_count = 0usize;

        let n_defs = prioritized.len();
        for (idx, (def_id, requested_lod, px)) in prioritized.into_iter().enumerate() {
            let Some((source_feature_id, bounds, closed, digests, known_bytes)) =
                self.templates.get(&def_id).map(|t| {
                    (
                        t.source_feature_id.clone(),
                        t.bounds,
                        t.closed,
                        t.digests.clone(),
                        t.known_lod_bytes.clone(),
                    )
                })
            else {
                continue;
            };

            let proxy = bounding_box_proxy_mesh(def_id.clone(), LodTier::Coarse, bounds, closed);
            let proxy_bytes = mesh_resident_bytes(&proxy);
            let remaining_after = n_defs.saturating_sub(idx + 1);
            let min_reserve_for_rest = remaining_after.saturating_mul(proxy_bytes);
            let allowed_for_def = self
                .frame_budget_bytes
                .saturating_sub(frame_retained_bytes)
                .saturating_sub(min_reserve_for_rest);

            let fine_bucket = fine_resolution_bucket_px(px);
            let ladder: &[LodTier] = match requested_lod {
                LodTier::Fine => &[LodTier::Fine, LodTier::Medium, LodTier::Coarse],
                LodTier::Medium => &[LodTier::Medium, LodTier::Coarse],
                LodTier::Coarse => &[LodTier::Coarse],
            };

            let mut loaded_mesh: Option<(LodTier, DefinitionMesh, usize)> = None;
            for &candidate_lod in ladder {
                let res_bucket = if candidate_lod == LodTier::Fine {
                    fine_bucket
                } else {
                    0
                };
                // Skip tiers already known to exceed either the cache cap or remaining frame cap
                // so we never trigger transient overshoots above `max_total_budget_bytes`.
                if let Some(&known) = known_bytes.get(&(candidate_lod, res_bucket))
                    && (known > self.cache_budget_bytes || known > allowed_for_def)
                {
                    continue;
                }
                if candidate_lod == LodTier::Fine
                    && let Some(&med) = known_bytes.get(&(LodTier::Medium, 0))
                    && (med > self.cache_budget_bytes || med > allowed_for_def)
                {
                    continue;
                }

                let Some(&base_digest) = digests.get(&candidate_lod) else {
                    continue;
                };
                let digest = digest_for_bucket(base_digest, candidate_lod, res_bucket);
                let key = MeshCacheKey::new(def_id.clone(), digest, candidate_lod);
                let (mesh_cloned, mesh_bytes) = {
                    let mesh = self.disk_cache.get_or_load(&key, || {
                        // Materialize local display geometry transiently ONLY on a RAM+disk miss
                        // and drop immediately once tessellated into `DefinitionMesh`.
                        match resolve_definition_body(session, &source_feature_id) {
                            Some(body) => {
                                let local = display::entity(body, "", true, Placement::default());
                                let (ref_cam, ref_vp) = if candidate_lod == LodTier::Fine {
                                    fine_reference_camera(bounds, res_bucket)
                                } else {
                                    (*camera, viewport)
                                };
                                DefinitionMesh::from_local_entity(
                                    def_id.clone(),
                                    candidate_lod,
                                    &local,
                                    &ref_cam,
                                    ref_vp,
                                )
                            }
                            None => bounding_box_proxy_mesh(
                                def_id.clone(),
                                candidate_lod,
                                bounds,
                                closed,
                            ),
                        }
                    })?;
                    (mesh.clone(), mesh_resident_bytes(mesh))
                };
                if let Some(tpl) = self.templates.get_mut(&def_id) {
                    tpl.known_lod_bytes
                        .insert((candidate_lod, res_bucket), mesh_bytes);
                    tpl.active_digests.insert(candidate_lod, digest);
                }

                if mesh_bytes <= self.cache_budget_bytes && mesh_bytes <= allowed_for_def {
                    loaded_mesh = Some((candidate_lod, mesh_cloned, mesh_bytes));
                    break;
                }
                // Evict oversized entry from RAM cache before trying a coarser LOD.
                self.disk_cache.shrink_resident_to(self.cache_budget_bytes);
            }

            if let Some((chosen_lod, mesh, bytes)) = loaded_mesh {
                if chosen_lod < requested_lod {
                    downgraded_definition_count += 1;
                }
                frame_retained_bytes = frame_retained_bytes.saturating_add(bytes);
                resolved_lods.insert(def_id, chosen_lod);
                bank.insert(mesh);
            } else if frame_retained_bytes.saturating_add(proxy_bytes) <= self.frame_budget_bytes {
                frame_retained_bytes = frame_retained_bytes.saturating_add(proxy_bytes);
                proxy_definition_count += 1;
                resolved_lods.insert(def_id, LodTier::Coarse);
                bank.insert(proxy);
            } else {
                deferred_definition_count += 1;
            }
        }

        // Enforce strict combined memory budget across BOTH resident cache and active frame bank!
        let max_cache_allowed = self
            .max_total_budget_bytes
            .saturating_sub(frame_retained_bytes)
            .min(self.cache_budget_bytes);
        self.disk_cache.shrink_resident_to(max_cache_allowed);

        let occs = self.bvh.occurrences();
        let mut instances = Vec::with_capacity(query.visible.len());
        for vis in &query.visible {
            let Some(&chosen_lod) = resolved_lods.get(&vis.definition_id) else {
                continue;
            };
            let occ = &occs[vis.occurrence_index];
            let emphasis_flags = self
                .occurrence_emphasis
                .get(vis.occurrence_index)
                .copied()
                .unwrap_or(0);
            // Assign dense frame-local `occurrence_id` (`0..instances.len()`) so GPU picking
            // (`InstancedMesh::entity_id` / `pick_instanced_entity`) stays 1:1 with `scene.instances`
            // even when earlier BVH occurrences were frustum-culled!
            let frame_occurrence_id = instances.len() as u32;
            instances.push(InstanceRecord {
                entity_id: occ.entity_id.clone(),
                definition_id: occ.definition_id.clone(),
                lod: chosen_lod,
                model_mat: occ.model_mat,
                normal_mat: normal_matrix_from_model(occ.model_mat),
                occurrence_id: frame_occurrence_id,
                emphasis_flags,
                color_tint: [1.0, 1.0, 1.0, 1.0],
            });
        }

        let cache_stats = self.disk_cache.stats();
        let total_retained_bytes = cache_stats
            .resident_bytes
            .saturating_add(frame_retained_bytes);
        if total_retained_bytes > self.peak_total_retained_bytes {
            self.peak_total_retained_bytes = total_retained_bytes;
        }
        let peak_resident_ratio = if self.eager_expansion_bytes > 0 {
            self.peak_total_retained_bytes as f64 / self.eager_expansion_bytes as f64
        } else {
            0.0
        };

        Ok(StreamedFrame {
            visible_occurrences: query.visible,
            scene: InstancedScene::new(bank, instances),
            cache_stats,
            frame_retained_bytes,
            total_retained_bytes,
            peak_total_retained_bytes: self.peak_total_retained_bytes,
            downgraded_definition_count,
            proxy_definition_count,
            deferred_definition_count,
            bvh_nodes_visited: query.nodes_visited,
            bvh_subtrees_culled: query.subtrees_culled,
            total_occurrences: query.total_occurrences,
            world_bounds: self.bvh.world_bounds(),
            eager_expansion_bytes: self.eager_expansion_bytes,
            peak_resident_ratio,
        })
    }
}

/// Resolve the underlying local-space B-Rep [`cadio_model::Body`] for `source_feature_id` from
/// `session` without retaining display triangle buffers inside [`StreamingSessionCache`].
fn resolve_definition_body<'a>(
    session: &'a Session,
    source_feature_id: &str,
) -> Option<&'a cadio_model::Body> {
    let feature = session
        .computed_features()
        .iter()
        .find(|f| f.id == source_feature_id)?;
    if let Some(placed) = links::placed_body(session, feature, |f| f.placement) {
        return Some(placed.body.as_ref());
    }
    feature.body.as_deref()
}

/// Quantize projected screen diameter into deterministic power-of-two resolution buckets
/// (`128..=4096` px) for projection-driven [`LodTier::Fine`] meshes so zooming in or enlarging the
/// viewport refines curved geometry instead of serving a stale far-zoom cache entry.
fn fine_resolution_bucket_px(projected_diameter_px: f32) -> u32 {
    if !projected_diameter_px.is_finite() || projected_diameter_px <= 128.0 {
        return 128;
    }
    let mut bucket = 128u32;
    while (bucket as f32) < projected_diameter_px && bucket < 4096 {
        bucket = bucket.saturating_mul(2);
    }
    bucket.min(4096)
}

/// Mix a quantized screen-resolution bucket into the SHA-256 content digest for [`LodTier::Fine`].
fn digest_for_bucket(base: ContentDigest, lod: LodTier, px_bucket: u32) -> ContentDigest {
    if lod != LodTier::Fine {
        return base;
    }
    let mut buf = [0u8; 40];
    buf[..4].copy_from_slice(b"FINE");
    buf[4..8].copy_from_slice(&px_bucket.to_le_bytes());
    buf[8..40].copy_from_slice(&base.0);
    ContentDigest::sha256(&buf)
}

/// Build a canonical local-space isometric camera and viewport where `bounds` projects to
/// `px_bucket` pixels, ensuring [`LodTier::Fine`] tessellation scales strictly with `px_bucket`
/// regardless of world-space occurrence translation or viewing angle.
fn fine_reference_camera(bounds: Bounds, px_bucket: u32) -> (CameraState, Viewport) {
    let center = Vec3::new(
        0.5 * (bounds.min.x + bounds.max.x),
        0.5 * (bounds.min.y + bounds.max.y),
        0.5 * (bounds.min.z + bounds.max.z),
    );
    let diag = Vec3::new(
        bounds.max.x - bounds.min.x,
        bounds.max.y - bounds.min.y,
        bounds.max.z - bounds.min.z,
    )
    .length()
    .max(1e-3);
    let half_tan = (cadio_viewer::FIELD_OF_VIEW_Y * 0.5).tan();
    let dist = (diag / half_tan).max(1e-2);
    let mut cam = CameraState::new(center, dist);
    cam.set_z_up(true);
    cam.set_orbit(std::f32::consts::FRAC_PI_4, 0.615_479_7);
    let side = (px_bucket as f32).max(128.0) * 2.0;
    (cam, Viewport::new(side, side))
}

/// Build a compact deterministic 12-triangle axis-aligned bounding-box proxy [`DefinitionMesh`]
/// used only when full curved/fine tessellations exceed the configured streaming memory budget.
fn bounding_box_proxy_mesh(
    definition_id: DefinitionId,
    lod: LodTier,
    bounds: Bounds,
    closed: bool,
) -> DefinitionMesh {
    let min = bounds.min;
    let max = bounds.max;
    let p = [
        [min.x, min.y, min.z], // 0
        [max.x, min.y, min.z], // 1
        [max.x, max.y, min.z], // 2
        [min.x, max.y, min.z], // 3
        [min.x, min.y, max.z], // 4
        [max.x, min.y, max.z], // 5
        [max.x, max.y, max.z], // 6
        [min.x, max.y, max.z], // 7
    ];
    let quads: [([usize; 4], [f32; 3], u32); 6] = [
        ([0, 3, 2, 1], [0.0, 0.0, -1.0], 0),
        ([4, 5, 6, 7], [0.0, 0.0, 1.0], 1),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0], 2),
        ([3, 7, 6, 2], [0.0, 1.0, 0.0], 3),
        ([0, 4, 7, 3], [-1.0, 0.0, 0.0], 4),
        ([1, 2, 6, 5], [1.0, 0.0, 0.0], 5),
    ];
    let mut face_vertices = Vec::with_capacity(36);
    for (q, normal, owner) in quads {
        for idx in [q[0], q[1], q[2], q[0], q[2], q[3]] {
            face_vertices.push(LocalFaceVertex {
                position: p[idx],
                normal,
                face_owner: owner,
            });
        }
    }
    let edges_idx: [(usize, usize); 12] = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    let mut edge_segments = Vec::with_capacity(12);
    for (ei, (a, b)) in edges_idx.into_iter().enumerate() {
        edge_segments.push(LocalEdgeSegment {
            start: p[a],
            end: p[b],
            face_owner: 0,
            edge_owner: ei as u32,
        });
    }
    DefinitionMesh {
        definition_id,
        lod,
        face_vertices,
        edge_segments,
        local_bounds: bounds,
        closed,
    }
}

impl Session {
    /// Count active visible body/occurrence features in the currently evaluated document.
    pub fn active_occurrence_count(&self) -> usize {
        self.computed_features()
            .iter()
            .filter(|f| {
                !f.suppressed && !f.hidden && (f.occurrence().is_some() || f.body.is_some())
            })
            .count()
    }

    /// Whether this live session exceeds [`LARGE_ASSEMBLY_STREAMING_THRESHOLD`] and should route
    /// world bounds, picking, and capture through [`StreamingSessionCache`].
    ///
    /// Disk-backed out-of-core streaming is explicitly disabled on `wasm32-unknown-unknown`.
    pub fn large_assembly_streaming_active(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.view.explode == 0.0
                && self.pending.is_none()
                && self.active_occurrence_count() >= LARGE_ASSEMBLY_STREAMING_THRESHOLD
        }
    }

    /// Whether the session's lazy [`StreamingSessionCache`] has been initialized.
    pub fn streaming_cache_active(&self) -> bool {
        self.streaming_cache.borrow().is_some()
    }

    /// Configure an explicit cache directory and combined resident byte budget for this live
    /// session's [`StreamingSessionCache`].
    pub fn configure_streaming_cache(
        &self,
        cache_dir: impl Into<PathBuf>,
        max_resident_bytes: usize,
    ) -> Result<(), CacheError> {
        let cache = StreamingSessionCache::new(cache_dir, max_resident_bytes)?;
        *self.streaming_cache.borrow_mut() = Some(SessionStreamingState {
            cache,
            owned_temp_dir: None,
        });
        Ok(())
    }

    /// Read live streaming cache telemetry if [`StreamingSessionCache`] has been initialized.
    pub fn streaming_cache_snapshot(&self) -> Option<LiveStreamingSnapshot> {
        let guard = self.streaming_cache.borrow();
        let state = guard.as_ref()?;
        let stats = state.cache.disk_cache().stats();
        Some(LiveStreamingSnapshot {
            max_resident_bytes: state.cache.max_resident_bytes(),
            resident_bytes: stats.resident_bytes,
            peak_total_retained_bytes: state.cache.peak_total_retained_bytes(),
            eager_expansion_bytes: state.cache.eager_expansion_bytes(),
            total_occurrences: state.cache.bvh().occurrences().len(),
            world_bounds: state.cache.bvh().world_bounds(),
        })
    }

    pub(super) fn invalidate_streaming_cache(&self) {
        if let Some(state) = self.streaming_cache.borrow_mut().as_mut() {
            state.cache.invalidate();
        }
    }

    fn with_streaming_cache<R>(
        &self,
        f: impl FnOnce(&mut StreamingSessionCache) -> R,
    ) -> Result<R, CacheError> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = f;
            Err(CacheError::Io {
                path: PathBuf::new(),
                source: std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "disk-backed StreamingSessionCache is not supported on wasm32",
                ),
            })
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut guard = self.streaming_cache.borrow_mut();
            let state = match guard.as_mut() {
                Some(state) => state,
                None => {
                    let seq = NEXT_LIVE_CACHE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let dir = std::env::temp_dir()
                        .join(format!("cadio-live-stream-{}-{seq}", std::process::id()));
                    let cache = StreamingSessionCache::new(&dir, DEFAULT_STREAMING_BUDGET_BYTES)?;
                    guard.insert(SessionStreamingState {
                        cache,
                        owned_temp_dir: Some(dir),
                    })
                }
            };
            Ok(f(&mut state.cache))
        }
    }

    fn streaming_sync_viewport(&self) -> Viewport {
        let vp = self.view.viewport;
        if vp.width > 1.0 && vp.height > 1.0 {
            vp
        } else {
            Viewport::new(1280.0, 720.0)
        }
    }

    /// Stream one frustum-culled, LRU-bounded viewport frame directly from this live [`Session`].
    pub fn stream_frame(
        &self,
        camera: &CameraState,
        viewport: Viewport,
        lod_policy: LodPolicy,
    ) -> Result<StreamedFrame, CacheError> {
        self.with_streaming_cache(|cache| cache.stream_frame(self, camera, viewport, lod_policy))?
    }

    pub(super) fn streaming_world_bounds(&self) -> Option<Bounds> {
        let cam = self.view.camera;
        let vp = self.streaming_sync_viewport();
        self.with_streaming_cache(|cache| {
            cache.sync_session(self, &cam, vp);
            cache.bvh().world_bounds()
        })
        .ok()
        .flatten()
    }

    pub(super) fn streaming_entity_bounds(&self, id: &str) -> Option<Bounds> {
        let cam = self.view.camera;
        let vp = self.streaming_sync_viewport();
        self.with_streaming_cache(|cache| {
            cache.sync_session(self, &cam, vp);
            cache
                .bvh()
                .occurrences()
                .iter()
                .find(|occ| occ.entity_id.as_str() == id)
                .map(|occ| occ.world_bounds)
        })
        .ok()
        .flatten()
    }

    pub(super) fn streaming_has_entity(&self, id: &str) -> bool {
        let cam = self.view.camera;
        let vp = self.streaming_sync_viewport();
        self.with_streaming_cache(|cache| {
            cache.sync_session(self, &cam, vp);
            cache
                .bvh()
                .occurrences()
                .iter()
                .any(|occ| occ.entity_id.as_str() == id)
        })
        .unwrap_or(false)
    }

    pub(super) fn streaming_pick_entity(&self, id: &str) -> Option<cadio_viewer::Pick> {
        let cam = self.view.camera;
        let vp = self.streaming_sync_viewport();
        self.with_streaming_cache(|cache| {
            cache.sync_session(self, &cam, vp);
            cache
                .bvh()
                .occurrences()
                .iter()
                .find(|occ| occ.entity_id.as_str() == id)
                .map(|occ| cadio_viewer::Pick::entity(occ.entity_id.clone()))
        })
        .ok()
        .flatten()
    }

    pub(super) fn streaming_pick_at(
        &self,
        x: f32,
        y: f32,
        tolerance: f32,
    ) -> Option<cadio_viewer::Pick> {
        let cam = self.view.camera;
        let vp = self.view.viewport;
        if vp.width <= 1.0 || vp.height <= 1.0 {
            return None;
        }
        let candidate_ids: Vec<String> = self
            .with_streaming_cache(|cache| {
                cache.sync_session(self, &cam, vp);
                let occs = cache.bvh().occurrences();
                let indices: Vec<usize> = match FrustumPlanes::from_camera(&cam, vp) {
                    Some(frustum) => cache
                        .bvh()
                        .visible_occurrences(&frustum, &cam, vp, LodPolicy::default())
                        .visible
                        .into_iter()
                        .map(|v| v.occurrence_index)
                        .collect(),
                    None => (0..occs.len()).collect(),
                };
                let mut ids = Vec::new();
                for idx in indices {
                    let occ = &occs[idx];
                    if bounds_hit_screen_point(occ.world_bounds, &cam, vp, x, y, tolerance) {
                        ids.push(occ.entity_id.as_str().to_owned());
                    }
                }
                ids
            })
            .ok()?;
        if candidate_ids.is_empty() {
            return None;
        }
        let wanted: BTreeSet<&str> = candidate_ids.iter().map(String::as_str).collect();
        let features = self.computed_features();
        let instance_ids: BTreeSet<&str> = features
            .iter()
            .filter(|f| f.occurrence_definition().is_some())
            .map(|f| f.id.as_str())
            .collect();
        let mut candidates = Vec::with_capacity(wanted.len());
        for feature in features {
            if !wanted.contains(feature.id.as_str()) {
                continue;
            }
            if feature
                .occurrence_definition()
                .is_some_and(|id| instance_ids.contains(id))
            {
                if let Some(placed) = links::placed_body(self, feature, |f| f.placement) {
                    candidates.push(display::entity(
                        placed.body,
                        &feature.id,
                        true,
                        placed.placement,
                    ));
                }
            } else if let Some(body) = feature.body.as_ref() {
                candidates.push(display::entity(body, &feature.id, true, feature.placement));
            }
        }
        crate::session::resolve_pick_with_section(
            &candidates,
            &cam,
            vp,
            cadio_viewer::Point2::new(x, y),
            self.view.selection.filter(),
            tolerance,
            self.view.section.clip_plane_equation(),
        )
    }
}

fn bounds_hit_screen_point(
    bounds: Bounds,
    camera: &CameraState,
    viewport: Viewport,
    x: f32,
    y: f32,
    tolerance: f32,
) -> bool {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut any_in_front = false;
    for cx in [bounds.min.x, bounds.max.x] {
        for cy in [bounds.min.y, bounds.max.y] {
            for cz in [bounds.min.z, bounds.max.z] {
                match camera.project(Vec3::new(cx, cy, cz), viewport) {
                    Some(proj) if proj.depth > 0.0 => {
                        any_in_front = true;
                        min_x = min_x.min(proj.screen.x);
                        max_x = max_x.max(proj.screen.x);
                        min_y = min_y.min(proj.screen.y);
                        max_y = max_y.max(proj.screen.y);
                    }
                    _ => {
                        // A corner sits on or behind the camera plane: conservatively include so
                        // near-plane straddling occurrences never suffer a false-negative pick.
                        return true;
                    }
                }
            }
        }
    }
    any_in_front
        && x >= min_x - tolerance
        && x <= max_x + tolerance
        && y >= min_y - tolerance
        && y <= max_y + tolerance
}
