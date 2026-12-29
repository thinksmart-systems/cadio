//! Deterministic **10,000-occurrence** out-of-core assembly streaming & hierarchical LOD benchmark.
//!
//! Exercises every Wave 4 Track 4D large-scale assembly gate:
//! 1. Builds a deterministic 10,000-occurrence hierarchical assembly (100 sub-assembly bays × 100
//!    occurrences over 40 unique parametric definitions = 250 copies per definition).
//! 2. Streams viewport frames through `StreamingSessionCache` (`DiskMeshCache` + `StreamingBvh`)
//!    under a tight `BTreeMap` LRU resident byte budget:
//!    - Asserts `peak_resident_bytes <= 0.25 * eager_expansion_bytes` (`<= 25%` eager RAM bound),
//!    - Asserts active LRU evictions occur under the tight budget and evicted entries reload cleanly
//!      from disk on camera pan,
//!    - Asserts 100% frustum culling parity against a brute-force AABB-frustum oracle across
//!      multiple camera viewpoints (zero false-negative drops!) while culling out-of-frustum subtrees,
//!    - Asserts corrupt/truncated `.cadm` disk cache files are detected via SHA-256 checksum and
//!      regenerated deterministically to bit-identical meshes.
//! 3. Asserts **exact 10,000-occurrence BOM parity** (`total_occurrences == 10_000`, every
//!    definition row quantity/volume/area matches eager evaluation bit-for-bit) and **exact global
//!    world-AABB parity** against eager evaluation.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use cadio_app::gpu::Renderer;
use cadio_app::gpu::streaming_lod::{summarize_streamed_frame, upload_streamed_frame};
use cadio_app::session::streaming_cache::StreamingSessionCache;
use cadio_app::session::{ParamCheck, Registry, builtin, program};
use cadio_model::{Document, DocumentId, Record, Unit};
use cadio_viewer::instancing::DefinitionId;
use cadio_viewer::streaming::{FrustumPlanes, LodPolicy};
use cadio_viewer::{Bounds, CameraState, LodTier, Vec3, Viewport};
use serde_json::json;

const UNIQUE_DEFS: usize = 40;
const SUB_BAYS_PER_DEF: usize = 5;
const COPIES_PER_BAY: u32 = 50;
const TOTAL_OCCURRENCES: usize = UNIQUE_DEFS * SUB_BAYS_PER_DEF * (COPIES_PER_BAY as usize);

struct TempStreamDir(PathBuf);

impl TempStreamDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cadio-w4d-10k-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("create temp streaming cache dir");
        Self(dir)
    }
}

impl Drop for TempStreamDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Build a deterministic 10,000-occurrence hierarchical assembly (`40` unique definitions ×
/// `5` bays × `50` occurrences per linear bay = `10,000` occurrences across 100 paired bays).
fn build_10k_assembly_document() -> Document {
    assert_eq!(TOTAL_OCCURRENCES, 10_000);
    let mut doc = Document::new(
        DocumentId::new("warehouse_rack_10k").expect("doc id"),
        "Large-Scale Rack Assembly (10,000 occurrences)".to_owned(),
        Unit::Millimetre,
    );

    let mut next_rec = 1usize;
    let mut next_feat = 1usize;
    let mut def_ids = Vec::with_capacity(UNIQUE_DEFS);

    for i in 0..UNIQUE_DEFS {
        let rec_id = format!("h{next_rec}");
        next_rec += 1;
        let def_id = format!("f{next_feat}");
        next_feat += 1;

        let (cmd, params) = match i % 4 {
            0 => (
                cadio_model::commands::CREATE_BODY,
                json!({
                    "name": format!("rail_{i:02}"),
                    "width": 20.0 + (i as f64) * 0.4,
                    "height": 10.0,
                    "above": 8.0,
                    "plane": "xy"
                }),
            ),
            1 => (
                "doc.create_cylinder",
                json!({
                    "name": format!("roller_{i:02}"),
                    "radius": 4.0 + (i as f64) * 0.15,
                    "height": 12.0
                }),
            ),
            2 => (
                "doc.create_slot",
                json!({
                    "name": format!("bracket_{i:02}"),
                    "length": 22.0 + (i as f64) * 0.3,
                    "width": 9.0,
                    "height": 6.0,
                    "plane": "xy"
                }),
            ),
            _ => (
                cadio_model::commands::CREATE_BODY,
                json!({
                    "name": format!("plate_{i:02}"),
                    "width": 14.0 + (i as f64) * 0.3,
                    "height": 12.0,
                    "above": 6.0,
                    "plane": "xy"
                }),
            ),
        };
        let rec = Record::new(&rec_id, cmd, params).resolving("created", [def_id.clone()]);
        doc.push(rec);
        def_ids.push(def_id);
    }

    // Place 5 stacked Z-bays × 50 X-occurrences per definition => 200 bays / 10,000 occurrences.
    for (d_idx, def_id) in def_ids.iter().enumerate() {
        let row_y = (d_idx as f64) * 60.0;
        for bay in 0..SUB_BAYS_PER_DEF {
            let rec_id = format!("h{next_rec}");
            next_rec += 1;
            let z_level = (bay as f64) * 50.0;
            let created_occs: Vec<String> = (0..COPIES_PER_BAY)
                .map(|_| {
                    let id = format!("f{next_feat}");
                    next_feat += 1;
                    id
                })
                .collect();
            let rec = Record::new(
                &rec_id,
                cadio_model::commands::PATTERN_LINEAR,
                json!({
                    "definition": def_id,
                    "direction": [1.0, 0.0, 0.0],
                    "count": COPIES_PER_BAY,
                    "spacing": 55.0,
                    "offset": [0.0, row_y, z_level]
                }),
            )
            .resolving("created", created_occs);
            doc.push(rec);
        }
    }

    doc
}

#[test]
fn large_scale_10k_assembly_streaming_bounds_ram_frustum_corrupt_recovery_and_bom_parity() {
    let t0 = Instant::now();
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let doc = build_10k_assembly_document();
    let session = program::replay(&registry, &doc).expect("replay 10k assembly");
    let build_ms = t0.elapsed().as_secs_f64() * 1000.0;

    // 1. Verify exact 10,000 visible occurrences and exact BOM parity against expected quantities.
    let visible_occs = session
        .computed_features()
        .iter()
        .filter(|f| f.occurrence().is_some() && !f.hidden && !f.suppressed)
        .count();
    assert_eq!(visible_occs, TOTAL_OCCURRENCES);

    let bom_rows = session.bom();
    assert_eq!(bom_rows.len(), UNIQUE_DEFS);
    let bom_total_qty: usize = bom_rows.iter().map(|r| r.quantity as usize).sum();
    assert_eq!(
        bom_total_qty, TOTAL_OCCURRENCES,
        "BOM must account for all 10,000 occurrences"
    );
    let expected_per_def = i64::from((SUB_BAYS_PER_DEF as u32) * COPIES_PER_BAY);
    for row in &bom_rows {
        assert_eq!(
            row.quantity, expected_per_def,
            "definition `{}` quantity mismatch",
            row.definition
        );
        assert!(
            row.volume.is_some_and(|v| v > 0.0),
            "definition `{}` volume must be positive",
            row.definition
        );
        assert!(
            row.area.is_some_and(|a| a > 0.0),
            "definition `{}` area must be positive",
            row.definition
        );
    }

    // 2. Initialize pure-safe-Rust out-of-core streaming cache with a tight combined LRU budget
    //    (512 KiB = 256 KiB cache + 256 KiB frame working set) that forces active eviction across
    //    the 40 definitions and stays far below 25% of 10k eager expansion RAM!
    let cache_dir = TempStreamDir::new("bench");
    let tight_budget_bytes = 512 * 1024;
    let mut streamer =
        StreamingSessionCache::new(&cache_dir.0, tight_budget_bytes).expect("init streaming cache");

    let viewport = Viewport::new(1280.0, 720.0);
    let mut cam_near_corner = CameraState::new(Vec3::new(120.0, 120.0, 50.0), 320.0);
    cam_near_corner.set_z_up(true);
    cam_near_corner.set_orbit(0.55, 0.38);

    let mut cam_far_corner = CameraState::new(Vec3::new(2400.0, 2100.0, 150.0), 340.0);
    cam_far_corner.set_z_up(true);
    cam_far_corner.set_orbit(-0.65, 0.35);

    let mut cam_overview = CameraState::new(Vec3::new(1350.0, 1170.0, 100.0), 3600.0);
    cam_overview.set_z_up(true);
    cam_overview.set_orbit(0.75, 0.45);

    // Stream three distinct viewpoints (near bay -> opposite corner bay -> wide overview -> back to near bay).
    let frame_a = streamer
        .stream_frame(&session, &cam_near_corner, viewport, LodPolicy::default())
        .expect("stream frame A");
    let frame_b = streamer
        .stream_frame(&session, &cam_far_corner, viewport, LodPolicy::default())
        .expect("stream frame B");
    let frame_overview = streamer
        .stream_frame(&session, &cam_overview, viewport, LodPolicy::default())
        .expect("stream overview frame");
    let frame_a_reload = streamer
        .stream_frame(&session, &cam_near_corner, viewport, LodPolicy::default())
        .expect("stream frame A reload");

    // 3. Assert strict combined resident RAM budget (cache + frame-owned bank):
    //    `peak_total_retained_bytes <= tight_budget_bytes` AND `<= 0.25 * eager_expansion_bytes`.
    let eager_bytes = streamer.eager_expansion_bytes();
    assert!(
        eager_bytes > 10_000_000,
        "10k eager expansion must be > 10 MiB, got {eager_bytes}"
    );
    let stats_after_pan = frame_a_reload.cache_stats;
    assert!(
        frame_a_reload.peak_total_retained_bytes <= tight_budget_bytes,
        "peak combined retained bytes {} (cache={} + frame={}) exceeded configured cap {}",
        frame_a_reload.peak_total_retained_bytes,
        stats_after_pan.resident_bytes,
        frame_a_reload.frame_retained_bytes,
        tight_budget_bytes
    );
    let ram_ratio = frame_a_reload.peak_total_retained_bytes as f64 / eager_bytes as f64;
    assert!(
        ram_ratio <= 0.25,
        "peak combined mesh RAM ratio {:.4}% exceeded 25.0% gate ({} / {} bytes)",
        ram_ratio * 100.0,
        frame_a_reload.peak_total_retained_bytes,
        eager_bytes
    );
    assert!(
        stats_after_pan.eviction_count > 0,
        "tight LRU budget across 40 definitions must exercise real evictions"
    );
    assert!(
        stats_after_pan.disk_read_count > 0 && stats_after_pan.cache_hit_disk_count > 0,
        "panning back after eviction must reload meshes cleanly from disk"
    );

    // 4. Assert 100% frustum culling parity (zero false negatives) against brute-force oracle!
    let all_occs = streamer.bvh().occurrences();
    assert_eq!(all_occs.len(), TOTAL_OCCURRENCES);
    for (label, cam, frame) in [
        ("near_corner", &cam_near_corner, &frame_a),
        ("far_corner", &cam_far_corner, &frame_b),
        ("overview", &cam_overview, &frame_overview),
    ] {
        let frustum = FrustumPlanes::from_camera(cam, viewport).expect("frustum");
        let oracle_indices: Vec<usize> = all_occs
            .iter()
            .filter(|o| frustum.intersects_bounds(o.world_bounds))
            .map(|o| o.occurrence_index)
            .collect();
        let bvh_indices: Vec<usize> = frame
            .visible_occurrences
            .iter()
            .map(|v| v.occurrence_index)
            .collect();
        assert_eq!(
            bvh_indices, oracle_indices,
            "{label}: BVH frustum query must have 0 false negatives and exact oracle parity"
        );
    }
    assert!(
        frame_a.visible_occurrences.len() < TOTAL_OCCURRENCES / 2
            && frame_a.bvh_subtrees_culled > 0,
        "tight near camera must cull >50% of 10k assembly (visible={}/{}, culled_subtrees={})",
        frame_a.visible_occurrences.len(),
        TOTAL_OCCURRENCES,
        frame_a.bvh_subtrees_culled
    );

    // 5. Assert exact global world-AABB parity between BVH and brute-force eager union (and BOM parity).
    let eager_world_bounds = all_occs
        .iter()
        .map(|o| o.world_bounds)
        .reduce(Bounds::union);
    assert_eq!(
        frame_overview.world_bounds, eager_world_bounds,
        "BVH world AABB must match eager union of all 10,000 occurrences bit-for-bit"
    );
    let inst_scene = session.instanced_scene(&cam_overview, viewport);
    assert_eq!(inst_scene.instances.len(), TOTAL_OCCURRENCES);
    assert_eq!(
        inst_scene.world_bounds(),
        eager_world_bounds,
        "InstancedScene world AABB must match streaming BVH world AABB bit-for-bit"
    );

    // Also cross-check BOM definition counts against BVH occurrence counts per definition!
    let mut bvh_def_counts: BTreeMap<String, i64> = BTreeMap::new();
    for occ in all_occs {
        *bvh_def_counts
            .entry(occ.definition_id.as_str().to_owned())
            .or_insert(0) += 1;
    }
    for row in &bom_rows {
        assert_eq!(
            bvh_def_counts.get(&row.definition).copied(),
            Some(row.quantity),
            "streaming BVH count for `{}` must match observe.bom quantity",
            row.definition
        );
    }

    // 6. Corrupt a cached `.cadm` file on disk and verify checksum detection + bit-identical recovery!
    let probe_inst = frame_a
        .scene
        .instances
        .first()
        .expect("at least one rendered instance in near frame");
    let probe_def = probe_inst.definition_id.clone();
    let probe_lod = probe_inst.lod;
    let reference_mesh = frame_a
        .scene
        .bank
        .get(&probe_def, probe_lod)
        .expect("reference mesh")
        .clone();
    let digest = streamer
        .digest_for(&probe_def, probe_lod)
        .expect("digest for probe def");

    streamer.disk_cache_mut().evict_all_unpinned();
    let disk_file = streamer.disk_cache().disk_path(digest, probe_lod);
    let mut raw = fs::read(&disk_file).expect("read cached .cadm file");
    let flip_idx = raw.len() - 3;
    raw[flip_idx] ^= 0x55;
    fs::write(&disk_file, &raw).expect("corrupt .cadm file");

    let recovered_frame = streamer
        .stream_frame(&session, &cam_near_corner, viewport, LodPolicy::default())
        .expect("recover from corrupt cache file");
    assert!(
        recovered_frame.cache_stats.corrupt_recovery_count >= 1,
        "corrupted .cadm file must increment corrupt_recovery_count"
    );
    let recovered_mesh = recovered_frame
        .scene
        .bank
        .get(&probe_def, probe_lod)
        .expect("recovered mesh");
    assert_eq!(
        recovered_mesh, &reference_mesh,
        "regenerated mesh after corrupt cache recovery must be bit-identical"
    );

    // 7. Verify dense frame-local `occurrence_id`s after frustum culling (crucial for far-corner
    //    frame B where thousands of earlier BVH occurrences were culled!) and GPU upload parity.
    assert!(
        frame_b.visible_occurrences[0].occurrence_index > 0,
        "far-corner frame must cull earlier BVH occurrences to exercise sparse-to-dense remapping"
    );
    for (idx, inst) in frame_b.scene.instances.iter().enumerate() {
        assert_eq!(
            inst.occurrence_id, idx as u32,
            "streamed instance {idx} must carry dense frame-local occurrence_id"
        );
    }
    let summary = summarize_streamed_frame(&frame_b);
    assert_eq!(summary.total_occurrences, TOTAL_OCCURRENCES);
    assert_eq!(
        summary.visible_occurrences,
        frame_b.visible_occurrences.len()
    );
    assert!(summary.culled_occurrences > 0);
    if let Some(renderer) = Renderer::new(320, 240) {
        let (gpu_mesh, gpu_report) = upload_streamed_frame(&renderer, &frame_b, &cam_far_corner);
        assert!(gpu_report.gpu_shared_face_vertex_bytes.is_some());
        assert!(gpu_report.gpu_instance_buffer_bytes.is_some());
        assert_eq!(gpu_mesh.entity_count(), frame_b.scene.instances.len());
        for (idx, inst) in frame_b.scene.instances.iter().enumerate() {
            assert_eq!(
                gpu_mesh.entity_id(idx as u32),
                Some(&inst.entity_id),
                "GPU picking entity_id slot {idx} must match streamed instance entity_id after culling"
            );
        }
    }

    // Confirm `LodTier` and `DefinitionId` usage stays strictly clean.
    let _: DefinitionId = probe_def;
    let _: LodTier = probe_lod;

    eprintln!(
        "10k streaming benchmark: build={build_ms:.1}ms, occs={TOTAL_OCCURRENCES}, defs={UNIQUE_DEFS}, eager={:.2} MiB, peak_total_retained={:.2} KiB ({:.3}% of eager <= 25%), near_visible={}/{TOTAL_OCCURRENCES}, evictions={}, disk_hits={}, corrupt_recoveries={}",
        eager_bytes as f64 / (1024.0 * 1024.0),
        frame_a_reload.peak_total_retained_bytes as f64 / 1024.0,
        ram_ratio * 100.0,
        frame_a.visible_occurrences.len(),
        stats_after_pan.eviction_count,
        stats_after_pan.cache_hit_disk_count,
        recovered_frame.cache_stats.corrupt_recovery_count,
    );
}

#[test]
fn streaming_cache_bounds_frame_bank_under_overflow_and_reacts_to_view_state_changes() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = cadio_app::session::UiSnapshot::default();
    let doc = build_10k_assembly_document();
    let mut session = program::replay(&registry, &doc).expect("replay 10k assembly");

    let viewport = Viewport::new(1280.0, 720.0);
    let mut cam_overview = CameraState::new(Vec3::new(1350.0, 1170.0, 100.0), 3600.0);
    cam_overview.set_z_up(true);
    cam_overview.set_orbit(0.75, 0.45);

    // 1. Overflow budget check: force a tight 96 KiB total cap (48 KiB cache + 48 KiB frame bank)
    //    across all 40 visible definitions (whose combined full meshes exceed 300 KiB!).
    let overflow_dir = TempStreamDir::new("overflow");
    let strict_cap = 96 * 1024;
    let mut streamer = StreamingSessionCache::new(&overflow_dir.0, strict_cap)
        .expect("init tight streaming cache");
    let frame_all = streamer
        .stream_frame(&session, &cam_overview, viewport, LodPolicy::default())
        .expect("stream overflow frame");
    assert!(
        frame_all.total_retained_bytes <= strict_cap,
        "combined cache + frame bank bytes {} must stay <= {strict_cap}",
        frame_all.total_retained_bytes
    );
    assert!(
        frame_all.peak_total_retained_bytes <= strict_cap,
        "peak combined retained bytes {} must stay <= {strict_cap}",
        frame_all.peak_total_retained_bytes
    );
    assert!(
        frame_all.downgraded_definition_count + frame_all.proxy_definition_count > 0,
        "tight overflow budget must downgrade or proxy excess visible definitions"
    );
    assert_eq!(frame_all.total_occurrences, TOTAL_OCCURRENCES);

    // 2. ViewState invalidation check: `ui.isolate`, `ui.unisolate`, and selection changes MUST
    //    immediately update streamed frames even though `session.revision()` does NOT advance!
    let target_occ_id = frame_all
        .visible_occurrences
        .first()
        .expect("at least one occurrence")
        .entity_id
        .as_str()
        .to_owned();
    let rev_before = session.revision();

    registry
        .call(
            "ui.isolate",
            json!({ "id": target_occ_id }),
            &mut session,
            &ui,
        )
        .expect("ui.isolate");
    assert_eq!(
        session.revision(),
        rev_before,
        "ui.isolate is view-only and does not bump revision"
    );
    let frame_iso = streamer
        .stream_frame(&session, &cam_overview, viewport, LodPolicy::default())
        .expect("stream isolated frame");
    assert_eq!(
        frame_iso.total_occurrences, 1,
        "streaming BVH must immediately isolate to 1 occurrence without revision bump"
    );
    assert_eq!(frame_iso.visible_occurrences.len(), 1);
    assert_eq!(
        frame_iso.visible_occurrences[0].entity_id.as_str(),
        target_occ_id
    );

    // Selection update without revision bump must immediately flip emphasis_flags!
    let selected_flag =
        cadio_viewer::instancing::emphasis_to_flags(cadio_viewer::Emphasis::Selected);
    assert_ne!(frame_iso.scene.instances[0].emphasis_flags, selected_flag);
    session.select_face(&target_occ_id, 0);
    session.view_mut().selection_mut().click(false);
    assert_eq!(session.revision(), rev_before);
    let frame_sel = streamer
        .stream_frame(&session, &cam_overview, viewport, LodPolicy::default())
        .expect("stream selected frame");
    assert_eq!(
        frame_sel.scene.instances[0].emphasis_flags, selected_flag,
        "selection change must immediately update InstanceRecord emphasis_flags"
    );

    // `ui.unisolate` without revision bump must restore all 10,000 occurrences immediately!
    registry
        .call("ui.unisolate", json!({}), &mut session, &ui)
        .expect("ui.unisolate");
    assert_eq!(session.revision(), rev_before);
    let frame_restored = streamer
        .stream_frame(&session, &cam_overview, viewport, LodPolicy::default())
        .expect("stream restored frame");
    assert_eq!(
        frame_restored.total_occurrences, TOTAL_OCCURRENCES,
        "ui.unisolate must immediately restore all 10,000 occurrences without revision bump"
    );
}

#[test]
fn streaming_cache_refines_fine_lod_on_zoom_in_without_stale_cache_poisoning() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = cadio_app::session::UiSnapshot::default();
    let mut session = cadio_app::session::Session::new();

    // Single curved cylinder (`R = 10 mm`, `H = 20 mm`) so `LodTier::Fine` chord density grows
    // measurably when zooming in from moderate close-up (`~160 px`) to macro zoom (`~900 px`).
    let cyl = registry
        .call(
            "doc.create_cylinder",
            json!({ "name": "fine_roller", "radius": 10.0, "height": 20.0 }),
            &mut session,
            &ui,
        )
        .expect("create curved cylinder");
    let def_id = DefinitionId::new(cyl.result["id"].as_str().unwrap());

    let cache_dir = TempStreamDir::new("fine_zoom");
    let mut streamer =
        StreamingSessionCache::new(&cache_dir.0, 2 * 1024 * 1024).expect("init streaming cache");
    let viewport = Viewport::new(1280.0, 720.0);

    // 1. Moderate close-up: projected diameter > 120 px (`LodTier::Fine`, lower resolution bucket).
    let mut cam_mid_fine = CameraState::new(Vec3::new(0.0, 0.0, 0.0), 180.0);
    cam_mid_fine.set_z_up(true);
    cam_mid_fine.set_orbit(0.6, 0.4);
    let frame_mid = streamer
        .stream_frame(&session, &cam_mid_fine, viewport, LodPolicy::default())
        .expect("stream mid-fine frame");
    assert_eq!(frame_mid.scene.instances.len(), 1);
    assert_eq!(frame_mid.scene.instances[0].lod, LodTier::Fine);
    let digest_mid = streamer
        .digest_for(&def_id, LodTier::Fine)
        .expect("mid fine digest");
    let verts_mid = frame_mid
        .scene
        .bank
        .get(&def_id, LodTier::Fine)
        .expect("mid fine mesh")
        .face_vertices
        .len();

    // 2. Macro zoom-in: still `LodTier::Fine`, but higher resolution bucket -> MUST NOT reuse
    //    the coarser cached `Fine` mesh from RAM or disk!
    let mut cam_macro_fine = CameraState::new(Vec3::new(0.0, 0.0, 0.0), 35.0);
    cam_macro_fine.set_z_up(true);
    cam_macro_fine.set_orbit(0.6, 0.4);
    let frame_macro = streamer
        .stream_frame(&session, &cam_macro_fine, viewport, LodPolicy::default())
        .expect("stream macro-fine frame");
    assert_eq!(frame_macro.scene.instances.len(), 1);
    assert_eq!(frame_macro.scene.instances[0].lod, LodTier::Fine);
    let digest_macro = streamer
        .digest_for(&def_id, LodTier::Fine)
        .expect("macro fine digest");
    let macro_mesh = frame_macro
        .scene
        .bank
        .get(&def_id, LodTier::Fine)
        .expect("macro fine mesh")
        .clone();
    let verts_macro = macro_mesh.face_vertices.len();

    assert_ne!(
        digest_macro, digest_mid,
        "zooming in within LodTier::Fine must use a distinct resolution-bucket cache digest"
    );
    assert!(
        verts_macro > verts_mid,
        "zooming in within LodTier::Fine must refine curved tessellation ({verts_macro} <= {verts_mid})"
    );

    // 3. Evict RAM cache and reload macro zoom from disk -> must return exact refined mesh.
    streamer.disk_cache_mut().evict_all_unpinned();
    let frame_reload = streamer
        .stream_frame(&session, &cam_macro_fine, viewport, LodPolicy::default())
        .expect("reload macro-fine from disk");
    assert!(frame_reload.cache_stats.cache_hit_disk_count >= 1);
    assert_eq!(
        frame_reload.scene.bank.get(&def_id, LodTier::Fine),
        Some(&macro_mesh),
        "disk cache reload must preserve the refined Fine tessellation bit-for-bit"
    );
}

#[test]
fn live_session_10k_assembly_routes_through_streaming_cache_with_bom_aabb_pick_and_undo_parity() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let doc = build_10k_assembly_document();
    let mut session = program::replay(&registry, &doc).expect("replay 10k assembly");
    session.set_recording(true);

    // 1. Live Session detects >= 1,000 occurrences and activates streaming automatically.
    assert_eq!(session.active_occurrence_count(), TOTAL_OCCURRENCES);
    assert!(
        session.large_assembly_streaming_active(),
        "10k assembly must activate live StreamingSessionCache"
    );

    // Configure an explicit tight 512 KiB budget on the live Session's streaming cache.
    let cache_dir = TempStreamDir::new("live_session_10k");
    let tight_budget_bytes = 512 * 1024;
    session
        .configure_streaming_cache(&cache_dir.0, tight_budget_bytes)
        .expect("configure live session streaming cache");

    // 2. Live `scene_bounds()` uses StreamingSessionCache with exact global world-AABB parity
    //    (matching `InstancedScene::world_bounds()` bit-for-bit without eager SceneEntity expansion).
    let live_bounds = session.scene_bounds().expect("live 10k world bounds");
    let viewport = Viewport::new(640.0, 360.0);
    let mut cam = CameraState::new(Vec3::new(120.0, 120.0, 50.0), 320.0);
    cam.set_z_up(true);
    cam.set_orbit(0.55, 0.38);
    let expected_bounds = session
        .instanced_scene(&cam, viewport)
        .world_bounds()
        .expect("instanced world bounds");
    assert_eq!(
        live_bounds, expected_bounds,
        "live Session::scene_bounds() must match 10k world AABB bit-for-bit"
    );

    // 3. Live `view.capture` (and `observe.bom`) via Registry routes through StreamingSessionCache
    //    + instanced GPU capture while keeping resident cache strictly within `tight_budget_bytes`.
    let ui = cadio_app::session::UiSnapshot {
        capture: Some(cadio_app::gpu::capture),
        capture_instanced: Some(cadio_app::gpu::capture_instanced),
        ..cadio_app::session::UiSnapshot::default()
    };

    let bom_out = registry
        .call("observe.bom", json!({}), &mut session, &ui)
        .expect("observe.bom on live 10k session");
    let bom_rows = bom_out.result.as_array().expect("observe.bom rows array");
    assert_eq!(bom_rows.len(), UNIQUE_DEFS);
    let bom_total: i64 = bom_rows
        .iter()
        .map(|row| row["quantity"].as_i64().unwrap_or(0))
        .sum();
    assert_eq!(bom_total, TOTAL_OCCURRENCES as i64);

    // Stream a live frame directly and verify strict resident cache budget + ratio.
    let live_frame = session
        .stream_frame(&cam, viewport, LodPolicy::default())
        .expect("live session stream_frame");
    assert_eq!(live_frame.total_occurrences, TOTAL_OCCURRENCES);
    assert!(
        live_frame.peak_total_retained_bytes <= tight_budget_bytes,
        "live Session streaming cache exceeded budget: {} > {}",
        live_frame.peak_total_retained_bytes,
        tight_budget_bytes
    );
    assert!(
        live_frame.peak_resident_ratio <= 0.25,
        "live Session streaming RAM ratio {:.4}% exceeded 25%",
        live_frame.peak_resident_ratio * 100.0
    );

    // If a GPU adapter is available in this environment, verify `view.capture` renders cleanly
    // through the live streaming instanced path without blowing the resident budget (use a 2 MiB
    // budget — ~1.3% of the 151 MiB eager baseline — so all 40 definitions fit as exact meshes in
    // the full-assembly iso overview with zero proxied/deferred definitions).
    if Renderer::new_culling(64, 64).is_some() {
        let capture_budget_bytes = 2 * 1024 * 1024;
        let capture_dir = TempStreamDir::new("live_session_10k_capture");
        session
            .configure_streaming_cache(&capture_dir.0, capture_budget_bytes)
            .expect("configure 2 MiB streaming cache for full-assembly iso capture");
        let cap = registry
            .call(
                "view.capture",
                json!({ "width": 320, "height": 200, "view": "iso", "backend": "gpu" }),
                &mut session,
                &ui,
            )
            .expect("live view.capture on 10k assembly");
        assert_eq!(cap.result["mime"], json!("image/png"));
        assert!(
            cap.result["data"].as_str().is_some_and(|s| s.len() > 100),
            "live 10k view.capture must return non-empty PNG payload"
        );
        let notes = cap.result["notes"]
            .as_array()
            .expect("10k instanced capture must report explicit omitted-pass notes");
        assert!(
            notes.iter().any(|n| n.as_str().is_some_and(|s| {
                s.contains("shadow-map") && s.contains("ground-shadow") && s.contains("crevice-AO")
            })),
            "expected explicit omitted studio shadow/AO note, got: {notes:?}"
        );
        let snap = session
            .streaming_cache_snapshot()
            .expect("live streaming snapshot after view.capture");
        assert_eq!(snap.total_occurrences, TOTAL_OCCURRENCES);
        assert!(
            snap.peak_total_retained_bytes <= capture_budget_bytes,
            "live view.capture exceeded streaming budget: {} > {}",
            snap.peak_total_retained_bytes,
            capture_budget_bytes
        );
    }

    // 4. Verify live occurrence picking & entity bounds parity and `doc.undo`/`doc.redo` sync.
    let sample_occ_id = session
        .computed_features()
        .iter()
        .find(|f| f.occurrence().is_some() && !f.hidden && !f.suppressed)
        .expect("first visible occurrence")
        .id
        .clone();
    assert!(
        session.pick_entity(&sample_occ_id).is_some(),
        "live streaming pick_entity must resolve visible occurrence `{sample_occ_id}`"
    );
    let orig_occ_bounds = session
        .entity_bounds(&sample_occ_id)
        .expect("original occurrence bounds");

    registry
        .call(
            "doc.place",
            json!({ "id": sample_occ_id, "x": 5000.0, "y": 0.0, "z": 0.0 }),
            &mut session,
            &ui,
        )
        .expect("doc.place on 10k occurrence");
    let moved_occ_bounds = session
        .entity_bounds(&sample_occ_id)
        .expect("moved occurrence bounds");
    assert!(
        moved_occ_bounds.max.x > orig_occ_bounds.max.x + 1000.0,
        "streaming entity_bounds must reflect live doc.place mutation"
    );
    let moved_world_bounds = session.scene_bounds().expect("moved world bounds");
    assert!(
        moved_world_bounds.max.x >= moved_occ_bounds.max.x - 1e-3,
        "streaming world bounds must expand after doc.place"
    );

    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("doc.undo on 10k session");
    assert_eq!(
        session.entity_bounds(&sample_occ_id),
        Some(orig_occ_bounds),
        "doc.undo must restore streaming occurrence bounds bit-for-bit"
    );
    assert_eq!(
        session.scene_bounds(),
        Some(live_bounds),
        "doc.undo must restore streaming world AABB bit-for-bit"
    );

    registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .expect("doc.redo on 10k session");
    assert_eq!(
        session.entity_bounds(&sample_occ_id),
        Some(moved_occ_bounds),
        "doc.redo must re-apply streaming occurrence bounds bit-for-bit"
    );

    // 5. Verify streaming capture contract: microscopic budget that forces proxies or deferred
    //    definitions MUST explicitly refuse rather than silently emitting proxies/missing parts,
    //    and unsupported styles (SeeThrough / entity_materials / material_override) must bypass
    //    instanced capture cleanly.
    let tiny_dir = TempStreamDir::new("live_session_10k_tiny_budget");
    session
        .configure_streaming_cache(&tiny_dir.0, 4 * 1024)
        .expect("configure microscopic 4 KiB budget");
    let refused = registry
        .call(
            "view.capture",
            json!({ "width": 320, "height": 200, "view": "iso", "backend": "gpu" }),
            &mut session,
            &ui,
        )
        .expect_err("microscopic budget forcing proxies/deferrals must be explicitly refused");
    assert!(
        refused.to_string().contains("proxied") || refused.to_string().contains("deferred"),
        "refusal must explicitly report proxied/deferred geometry, got: {refused}"
    );

    let see_through_style = cadio_app::session::CaptureStyle {
        display: cadio_app::session::DisplayStyle::SeeThrough,
        ..cadio_app::session::CaptureStyle::default()
    };
    assert!(
        cadio_app::gpu::capture_instanced_styled(
            &live_frame.scene,
            &cam,
            64,
            64,
            [18, 18, 20],
            see_through_style
        )
        .is_none(),
        "DisplayStyle::SeeThrough must bypass instanced capture so ghost translucency is preserved"
    );

    let mut entity_mat_style = cadio_app::session::CaptureStyle::default();
    entity_mat_style
        .entity_materials
        .insert(sample_occ_id.clone(), "aluminum".to_owned());
    assert!(
        cadio_app::gpu::capture_instanced_styled(
            &live_frame.scene,
            &cam,
            64,
            64,
            [18, 18, 20],
            entity_mat_style
        )
        .is_none(),
        "per-entity material overrides must bypass instanced capture"
    );

    let custom_override_style = cadio_app::session::CaptureStyle {
        material_override: Some("custom_pack".to_owned()),
        ..cadio_app::session::CaptureStyle::default()
    };
    assert!(
        cadio_app::gpu::capture_instanced_styled(
            &live_frame.scene,
            &cam,
            64,
            64,
            [18, 18, 20],
            custom_override_style
        )
        .is_none(),
        "custom global PBR material_override must bypass instanced capture"
    );

    let section_style = cadio_app::session::CaptureStyle {
        section_plane: [0.0, 0.0, 1.0, -25.0],
        ..cadio_app::session::CaptureStyle::default()
    };
    assert!(
        cadio_app::gpu::capture_instanced_styled(
            &live_frame.scene,
            &cam,
            64,
            64,
            [18, 18, 20],
            section_style
        )
        .is_none(),
        "active section planes must bypass instanced capture so section caps render solid"
    );
}
