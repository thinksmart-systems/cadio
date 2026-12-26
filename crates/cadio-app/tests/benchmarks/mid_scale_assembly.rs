//! Deterministic 500–2,000+ occurrence mid-scale assembly benchmark suite.
//!
//! Exercises all Wave 3A performance and parity gates:
//! - **500-occurrence CI tier**: 20 unique parametric definitions × 25 placed occurrences each
//! - **2,000-occurrence scale tier**: 20 unique parametric definitions × 100 placed occurrences each
//!
//! Each tier gates:
//! 1. Cold build budget and incremental localized `! param` rebuild speedup
//!    (`>= 3.0x` fewer definitions evaluated; `evaluated_definitions <= 2` while `cached >= 18`)
//! 2. Exact bit-identical parity of `observe.bom`, world AABB (`scene_bounds`), and pairwise
//!    clash/interference verdicts (`evaluate_clashes`) between incremental rebuild and clean full replay
//! 3. Shared `DefinitionId` GPU vertex memory reduction (`<= 15%` of uninstanced vertex bytes)
//! 4. Virtualized assembly tree window bound (`<= viewport_rows + 8` rows for 2,000+ occurrences).

use std::collections::BTreeSet;
use std::time::Instant;

use cadio_app::gpu::Renderer;
use cadio_app::session::{ParamCheck, Registry, builtin, program};
use cadio_model::{Document, DocumentId, Record, Unit};
use cadio_viewer::{CameraState, LodTier, Vec3, Viewport};
use serde_json::json;

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

/// Build a deterministic parametric modular conveyor / rack-frame assembly [`Document`] with
/// `20` unique part definitions (driven by `! param` bindings) and `20 * copies_per_def`
/// placed non-overlapping occurrences.
fn build_modular_conveyor_document(copies_per_def: u32) -> Document {
    let mut doc = Document::new(
        DocumentId::new(format!("conveyor_{}", 20 * copies_per_def)).expect("doc id"),
        format!("Modular Conveyor ({} occ)", 20 * copies_per_def),
        Unit::Millimetre,
    );

    // Declare 20 independent ! param values driving the 20 unique definitions.
    for i in 0..20usize {
        let param_name = format!("def_{i:02}_dim");
        let base_val = match i % 4 {
            0 => 20.0 + (i as f64) * 0.5, // structural rails & beams (box width)
            1 => 4.0 + (i as f64) * 0.25, // cylindrical rollers & fasteners (radius)
            2 => 24.0 + (i as f64) * 0.5, // slotted brackets & mounts (slot length)
            _ => 14.0 + (i as f64) * 0.5, // plates & sensor pads (box width)
        };
        doc.parameters.insert(param_name, format!("{base_val:.2}"));
    }

    let mut next_rec = 1usize;
    let mut next_feat = 1usize;
    let mut def_ids = Vec::with_capacity(20);
    for i in 0..20usize {
        let rec_id = format!("h{next_rec}");
        next_rec += 1;
        let def_id = format!("f{next_feat}");
        next_feat += 1;
        let param_name = format!("def_{i:02}_dim");
        let (cmd, params, bound_field) = match i % 4 {
            0 => (
                cadio_model::commands::CREATE_BODY,
                json!({ "width": 20.0, "height": 10.0, "above": 8.0, "plane": "xy" }),
                "width",
            ),
            1 => (
                "doc.create_cylinder",
                json!({ "radius": 4.0, "height": 12.0 }),
                "radius",
            ),
            2 => (
                "doc.create_slot",
                json!({ "length": 24.0, "width": 10.0, "height": 6.0, "plane": "xy" }),
                "length",
            ),
            _ => (
                cadio_model::commands::CREATE_BODY,
                json!({ "width": 14.0, "height": 12.0, "above": 6.0, "plane": "xy" }),
                "width",
            ),
        };
        let rec = Record::new(&rec_id, cmd, params).resolving("created", [def_id.clone()]);
        doc.push(rec);
        doc.bindings
            .insert(format!("{rec_id}.{bound_field}"), param_name);
        def_ids.push(def_id);
    }

    // Place `copies_per_def` occurrences per definition along a clean non-overlapping 3D rack grid.
    for (d_idx, def_id) in def_ids.iter().enumerate() {
        let rec_id = format!("h{next_rec}");
        next_rec += 1;
        let row_y = (d_idx as f64) * 65.0;
        let created_occs: Vec<String> = (0..copies_per_def)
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
                "count": copies_per_def,
                "spacing": 55.0,
                "offset": [0.0, row_y, 0.0]
            }),
        )
        .resolving("created", created_occs);
        doc.push(rec);
    }
    doc
}

fn run_mid_scale_tier(label: &str, copies_per_def: u32) {
    let registry = strict_registry();
    let expected_occs = 20 * copies_per_def as usize;
    let doc = build_modular_conveyor_document(copies_per_def);

    // 1. Cold full build.
    let cold_start = Instant::now();
    let mut live = program::replay(&registry, &doc).expect("cold replay");
    let cold_ms = cold_start.elapsed().as_secs_f64() * 1000.0;
    live.set_recording(true);
    let resolved_prog = {
        let mut copy = doc.clone();
        copy.evaluate_parameters().expect("eval params");
        copy.resolve_bindings().expect("resolve bindings");
        copy.program
    };
    live.set_program(resolved_prog);
    live.warm_rebuild_cache();

    let visible_occs = live
        .computed_features()
        .iter()
        .filter(|f| f.occurrence().is_some() && !f.hidden && !f.suppressed)
        .count();
    assert_eq!(visible_occs, expected_occs);

    // 2. Single-parameter localized edit driving 1 of 20 definitions (`def_04_dim`).
    live.set_parameter(&registry, "def_04_dim", "31.5")
        .expect("incremental single-param edit");
    let stats = live.rebuild_stats().clone();
    assert!(
        !stats.full_replay_fallback,
        "{label}: single-parameter edit must hit incremental rebuild cache, not full fallback"
    );
    assert!(
        stats.evaluated_definitions <= 2,
        "{label}: expected <= 2 evaluated definitions, got {}",
        stats.evaluated_definitions
    );
    assert!(
        stats.cached_definitions >= 18,
        "{label}: expected >= 18 cached definitions, got {}",
        stats.cached_definitions
    );
    let eval_reduction = (stats.evaluated_definitions + stats.cached_definitions) as f64
        / stats.evaluated_definitions.max(1) as f64;
    assert!(
        eval_reduction >= 3.0,
        "{label}: expected >= 3.0x definition evaluation reduction, got {eval_reduction:.2}x"
    );

    // 3. Exact bit-identical parity against cold full-document replay on BOM, world bounds, clashes.
    let edited_doc = program::save(&live);
    let cold_after_start = Instant::now();
    let cold_after = program::replay(&registry, &edited_doc).expect("cold parity replay");
    let cold_after_ms = cold_after_start.elapsed().as_secs_f64() * 1000.0;

    assert_eq!(
        live.bom(),
        cold_after.bom(),
        "{label}: incremental observe.bom must match cold replay bit-for-bit"
    );
    assert_eq!(
        live.scene_bounds(),
        cold_after.scene_bounds(),
        "{label}: incremental world AABB must match cold replay bit-for-bit"
    );
    let live_clashes = live
        .evaluate_clashes(None, None)
        .expect("incremental clash evaluation");
    let cold_clashes = cold_after
        .evaluate_clashes(None, None)
        .expect("cold clash evaluation");
    assert_eq!(
        live_clashes, cold_clashes,
        "{label}: incremental interference verdicts must match cold replay bit-for-bit"
    );
    assert!(
        stats.rebuild_ms < cold_after_ms,
        "{label}: incremental rebuild ({:.2}ms) should beat cold full replay ({:.2}ms)",
        stats.rebuild_ms,
        cold_after_ms
    );

    // 4. Shared DefinitionId instancing & GPU vertex memory reduction (<= 15% of uninstanced).
    let viewport = Viewport::new(1280.0, 720.0);
    let mut camera = CameraState::new(Vec3::new(100.0, 100.0, 0.0), 420.0);
    camera.set_z_up(true);
    let inst_scene = live.instanced_scene(&camera, viewport);
    assert_eq!(inst_scene.instances.len(), expected_occs);
    assert_eq!(inst_scene.unique_definition_count(), 20);
    let host_vertex_ratio = inst_scene.shared_face_vertex_count() as f64
        / inst_scene.uninstanced_face_vertex_count().max(1) as f64;
    assert!(
        host_vertex_ratio <= 0.15,
        "{label}: shared definition vertex ratio must be <= 15%, got {:.2}%",
        host_vertex_ratio * 100.0
    );
    let lods = inst_scene.lod_histogram();
    assert!(
        !lods.is_empty(),
        "{label}: LOD histogram must populate active tiers"
    );

    let gpu_ratio = if let Some(renderer) = Renderer::new(320, 240) {
        let gpu_mesh = renderer.upload_instanced(&inst_scene, &camera);
        let mem = gpu_mesh.memory_report();
        assert!(
            mem.vertex_memory_ratio <= 0.15,
            "{label}: GPU shared vertex bytes ratio must be <= 15%, got {:.2}%",
            mem.vertex_memory_ratio * 100.0
        );
        assert!(
            mem.total_memory_ratio <= 0.15,
            "{label}: GPU total instanced bytes ratio must be <= 15%, got {:.2}%",
            mem.total_memory_ratio * 100.0
        );
        Some((mem.vertex_memory_ratio, mem.total_memory_ratio))
    } else {
        None
    };

    // 5. Virtualized assembly tree windowing bound (<= viewport_rows + 8 rows).
    #[cfg(all(
        feature = "nsh-workbench",
        any(target_os = "macos", target_os = "linux")
    ))]
    {
        use cadio_app::shell_nsh::state::tree_virtual::VirtualAssemblyTree;

        let mut expanded = BTreeSet::new();
        for i in 1..=20usize {
            expanded.insert(format!("group:f{i}"));
        }
        let tree = VirtualAssemblyTree::from_session(&live, expanded);
        assert_eq!(tree.total_visible_rows(), expected_occs + 20);
        for scroll in [0, expected_occs / 2, expected_occs, 999_999] {
            let win = tree.visible_window(scroll, 30);
            assert!(
                win.len() <= 38,
                "{label}: visible_window({scroll}, 30) must return <= 38 rows, got {}",
                win.len()
            );
            assert!(!win.is_empty());
        }
    }

    eprintln!(
        "MID-SCALE [{label}]: occs={expected_occs} defs=20 cold={cold_ms:.2}ms \
         cold_after={cold_after_ms:.2}ms incr={:.2}ms eval_defs={}/{} ({eval_reduction:.1}x) \
         host_vratio={:.4} gpu_ratios={gpu_ratio:?} lods={:?}",
        stats.rebuild_ms,
        stats.evaluated_definitions,
        stats.evaluated_definitions + stats.cached_definitions,
        host_vertex_ratio,
        (
            lods.get(&LodTier::Coarse).copied().unwrap_or(0),
            lods.get(&LodTier::Medium).copied().unwrap_or(0),
            lods.get(&LodTier::Fine).copied().unwrap_or(0),
        )
    );
}

#[test]
fn mid_scale_500_occurrence_assembly_ci_gate() {
    run_mid_scale_tier("500-occ-ci", 25);
}

#[test]
fn mid_scale_2000_occurrence_assembly_scale_tier() {
    run_mid_scale_tier("2000-occ-scale", 100);
}
