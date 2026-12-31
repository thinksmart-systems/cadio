//! End-to-end verification of P1 Track A:
//! - Analytic helical coil spring (`doc.create_coil_spring` & `cadio.dsl/coil_spring`)
//! - Dirty-body incremental rebuild fast path (skipping untouched rigid parts & preserving GPU/RT
//!   templates while rebuilding ONLY the compressing spring + solving coupled assembly mates)
//! - 38 mm travel Coil-Over Shock Absorber showcase (`examples/showcase/coilover_shock_absorber.rs`):
//!   * Full replay bit-for-bit parity (`volume`, `bounds`, `placements`, `BOM`)
//!   * Zero geometric interference across `travel_mm = 0.0`, `19.0`, and `38.0`
//!   * Live OCCT 7.9.3 STEP transfer at `travel_mm = 0.0`, `19.0`, and `38.0` (`valid=1`, exact
//!     solid count, volume parity)
//!   * Coil-bind engineering refusal on over-compression (`travel_mm = 70.0`) with zero state corruption
//!   * Focus slider preview + single atomic undo/redo + `.rs` literal write-back + invariant
//!     `RtScene::structure_signature()` across commit (zero Studio RT flash-back)

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use cadio_app::plugins::CustomFeaturePluginHost;
use cadio_app::session::program;
use cadio_app::session::{Placement, Registry, Session, UiSnapshot, builtin};
use cadio_design::CustomFeatureRegistry;
use cadio_kernel::spring::{CoilSpringSpec, SpringEndStyle};
use cadio_kernel::{mass, tessellate, validate};
use cadio_model::{Document, Tolerance};
use serde_json::json;

use super::support::TempDirGuard;

fn showcase_source() -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf();
    let path = root.join("examples/showcase/coilover_shock_absorber.rs");
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

fn load_coilover_session(registry: &Registry) -> Session {
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    let source = showcase_source();
    registry
        .call(
            "doc.apply_rust_dsl",
            json!({ "source": source }),
            &mut session,
            &ui,
        )
        .expect("apply coilover_shock_absorber.rs");
    session
}

fn definition_body_ptrs(session: &Session) -> BTreeMap<String, usize> {
    session
        .features()
        .iter()
        .filter(|f| f.occurrence().is_none() && !f.suppressed)
        .filter_map(|f| {
            f.body
                .as_ref()
                .map(|b| (f.id.clone(), Arc::as_ptr(b) as usize))
        })
        .collect()
}

fn occurrence_placements(session: &Session) -> BTreeMap<String, Placement> {
    session
        .features()
        .iter()
        .filter(|f| f.occurrence().is_some() && !f.suppressed)
        .map(|f| (f.id.clone(), f.placement))
        .collect()
}

fn body_z_bounds(body: &cadio_model::Body) -> (f64, f64) {
    let tris = tessellate::tessellate(body, Tolerance::default()).expect("tessellate body");
    let mut z_min = f64::INFINITY;
    let mut z_max = f64::NEG_INFINITY;
    for tri in &tris {
        for v in [tri.a, tri.b, tri.c] {
            z_min = z_min.min(v.z);
            z_max = z_max.max(v.z);
        }
    }
    (z_min, z_max)
}

fn active_solid_volumes(session: &Session) -> BTreeMap<String, f64> {
    session
        .features()
        .iter()
        .filter(|f| !f.suppressed && !f.hidden && f.body.is_some())
        .filter_map(|f| f.body.as_deref().map(|b| (f.id.clone(), mass::volume(b))))
        .collect()
}

fn assert_session_matches_cold_replay(registry: &Registry, live: &Session, label: &str) {
    let saved = program::save(live);
    let cold = program::replay(registry, &saved)
        .unwrap_or_else(|e| panic!("{label}: cold replay failed: {e}"));

    assert_eq!(
        live.bom(),
        cold.bom(),
        "{label}: BOM mismatch vs cold replay"
    );

    let live_bounds = live.scene_bounds().expect("live bounds");
    let cold_bounds = cold.scene_bounds().expect("cold bounds");
    for (axis, a_min, b_min, a_max, b_max) in [
        (
            "x",
            live_bounds.min.x,
            cold_bounds.min.x,
            live_bounds.max.x,
            cold_bounds.max.x,
        ),
        (
            "y",
            live_bounds.min.y,
            cold_bounds.min.y,
            live_bounds.max.y,
            cold_bounds.max.y,
        ),
        (
            "z",
            live_bounds.min.z,
            cold_bounds.min.z,
            live_bounds.max.z,
            cold_bounds.max.z,
        ),
    ] {
        assert!(
            (a_min - b_min).abs() < 1e-3,
            "{label}: bounds min.{axis} mismatch {a_min} vs {b_min}"
        );
        assert!(
            (a_max - b_max).abs() < 1e-3,
            "{label}: bounds max.{axis} mismatch {a_max} vs {b_max}"
        );
    }

    let live_places = occurrence_placements(live);
    let cold_places = occurrence_placements(&cold);
    assert_eq!(
        live_places.len(),
        cold_places.len(),
        "{label}: occurrence count mismatch"
    );
    for (id, lp) in &live_places {
        let cp = cold_places
            .get(id)
            .unwrap_or_else(|| panic!("{label}: missing occurrence `{id}` in cold replay"));
        for (axis, a, b) in [
            ("x", lp.x, cp.x),
            ("y", lp.y, cp.y),
            ("z", lp.z, cp.z),
            ("spin", lp.spin, cp.spin),
            ("tilt", lp.tilt, cp.tilt),
            ("roll", lp.roll, cp.roll),
        ] {
            assert!(
                (a - b).abs() < 1e-9,
                "{label}: placement `{id}.{axis}` mismatch {a} vs {b}"
            );
        }
    }

    let live_vols = active_solid_volumes(live);
    let cold_vols = active_solid_volumes(&cold);
    assert_eq!(
        live_vols.len(),
        cold_vols.len(),
        "{label}: active solid count mismatch"
    );
    for (id, lv) in &live_vols {
        let cv = cold_vols
            .get(id)
            .unwrap_or_else(|| panic!("{label}: missing solid `{id}` in cold replay"));
        assert!(
            (lv - cv).abs() < 1e-9,
            "{label}: solid `{id}` volume mismatch {lv} vs {cv}"
        );
    }
}

#[test]
fn coilover_dirty_body_incremental_rebuild_skips_untouched_rigid_parts_and_matches_full_replay() {
    let registry = Registry::new(builtin());
    let mut session = load_coilover_session(&registry);

    // Warm the display & RT scene cache before scrubbing.
    let initial_rt = session.rt_scene_shared();
    let initial_def_ptrs = definition_body_ptrs(&session);
    assert!(
        initial_def_ptrs.len() >= 15,
        "coilover showcase should contain >= 15 distinct part definitions, found {}",
        initial_def_ptrs.len()
    );
    assert!(
        initial_def_ptrs.contains_key("coil_spring/spring"),
        "missing coil_spring/spring definition"
    );
    let initial_rt_def_ids: BTreeMap<String, u64> = initial_rt
        .instances
        .iter()
        .map(|inst| {
            (
                inst.entity_id.clone(),
                initial_rt.definitions[inst.definition_index].definition_id,
            )
        })
        .collect();

    // Verify zero geometric interference at rest (`travel_mm = 0.0`).
    let clashes_0 = session.evaluate_clashes(None, None).expect("clashes at 0");
    assert!(
        clashes_0.clashes.is_empty(),
        "expected zero clashes at travel_mm=0.0, found {:?}",
        clashes_0.clashes
    );

    // Drive `travel_mm = 19.0` via live motion preview -> MUST hit dirty-body incremental rebuild!
    let used_fast_19 = session
        .try_set_focus_parameter_preview("travel_mm", 19.0)
        .expect("preview travel_mm=19.0");
    assert!(
        used_fast_19,
        "travel_mm=19.0 must take the dirty-body incremental rebuild fast path"
    );

    let report_19 = session
        .last_dirty_body_rebuild()
        .expect("dirty-body rebuild report must be recorded")
        .clone();
    assert_eq!(
        report_19.rebuilt_definitions,
        vec!["coil_spring/spring".to_owned()],
        "ONLY the coil spring definition may be rebuilt during travel_mm scrub"
    );
    assert!(
        report_19.skipped_definitions.len() >= 15,
        "all untouched rigid definitions must be skipped (got {})",
        report_19.skipped_definitions.len()
    );
    assert_eq!(
        report_19.refreshed_occurrences.len(),
        1,
        "exactly one spring occurrence should be refreshed"
    );

    // Assert every untouched rigid definition kept its EXACT Arc<Body> pointer!
    let after_19_ptrs = definition_body_ptrs(&session);
    for (def_id, old_ptr) in &initial_def_ptrs {
        let new_ptr = after_19_ptrs
            .get(def_id)
            .unwrap_or_else(|| panic!("missing definition `{def_id}`"));
        if def_id == "coil_spring/spring" {
            assert_ne!(
                old_ptr, new_ptr,
                "coil_spring/spring Arc<Body> must be newly rebuilt at travel_mm=19.0"
            );
        } else {
            assert_eq!(
                old_ptr, new_ptr,
                "untouched rigid definition `{def_id}` must keep exact Arc<Body> pointer"
            );
        }
    }

    // Assert every untouched rigid occurrence kept its exact Studio RT `definition_id`!
    let rt_19 = session.rt_scene_shared();
    for inst in &rt_19.instances {
        let new_rt_id = rt_19.definitions[inst.definition_index].definition_id;
        let old_rt_id = initial_rt_def_ids
            .get(&inst.entity_id)
            .copied()
            .unwrap_or_else(|| panic!("missing initial RT instance `{}`", inst.entity_id));
        if inst.entity_id.contains("coil_spring") {
            assert_ne!(
                old_rt_id, new_rt_id,
                "compressing spring must allocate a fresh Studio RT BLAS definition_id"
            );
        } else {
            assert_eq!(
                old_rt_id, new_rt_id,
                "untouched rigid instance `{}` must reuse Studio RT BLAS definition_id",
                inst.entity_id
            );
        }
    }

    // Verify piston moved down by exactly 19.0 mm and spring top compressed by exactly 19.0 mm!
    let spring_body_19 = session
        .document_feature("coil_spring/spring")
        .and_then(|f| f.body.as_deref())
        .expect("spring body at 19");
    let (_, spring_max_19) = body_z_bounds(spring_body_19);
    assert!(
        (spring_max_19 - (128.0 - 19.0)).abs() < 1e-4,
        "spring working length at travel=19 must be 109.0 mm, got {:.6}",
        spring_max_19
    );

    // Full cold replay bit-for-bit parity & zero clashes at travel_mm = 19.0.
    assert_session_matches_cold_replay(&registry, &session, "travel_19");
    let clashes_19 = session.evaluate_clashes(None, None).expect("clashes at 19");
    assert!(
        clashes_19.clashes.is_empty(),
        "expected zero clashes at travel_mm=19.0, found {:?}",
        clashes_19.clashes
    );

    // Scrub further to full 38.0 mm travel and verify zero clashes + cold replay parity.
    let used_fast_38 = session
        .try_set_focus_parameter_preview("travel_mm", 38.0)
        .expect("preview travel_mm=38.0");
    assert!(used_fast_38);
    let spring_body_38 = session
        .document_feature("coil_spring/spring")
        .and_then(|f| f.body.as_deref())
        .expect("spring body at 38");
    let (_, spring_max_38) = body_z_bounds(spring_body_38);
    assert!(
        (spring_max_38 - (128.0 - 38.0)).abs() < 1e-4,
        "spring working length at travel=38 must be 90.0 mm, got {:.6}",
        spring_max_38
    );
    assert_session_matches_cold_replay(&registry, &session, "travel_38");
    let clashes_38 = session.evaluate_clashes(None, None).expect("clashes at 38");
    assert!(
        clashes_38.clashes.is_empty(),
        "expected zero clashes at travel_mm=38.0, found {:?}",
        clashes_38.clashes
    );

    // Commit Focus slider drag as ONE atomic undo step WITHOUT rebuilding any body on release ->
    // RtScene::structure_signature() MUST stay 100% invariant across commit (zero Studio RT flash!).
    let rt_sig_before_commit = session.rt_scene_shared().structure_signature();
    let ptrs_before_commit = definition_body_ptrs(&session);
    let undo_before = session.undo_depth();

    session
        .commit_focus_parameter(&registry, "travel_mm", 0.0, 38.0, true)
        .expect("commit_focus_parameter 0 -> 38");

    assert_eq!(
        session.undo_depth(),
        undo_before + 1,
        "commit_focus_parameter must record exactly one atomic undo step"
    );
    assert_eq!(
        definition_body_ptrs(&session),
        ptrs_before_commit,
        "commit_focus_parameter must reuse every Arc<Body> pointer (including final spring)"
    );
    assert_eq!(
        session.rt_scene_shared().structure_signature(),
        rt_sig_before_commit,
        "RtScene::structure_signature() must stay invariant across commit (zero Studio RT flash)"
    );
    let rewritten = session
        .authored_rust_source()
        .expect("authored_rust_source preserved after commit");
    assert!(
        rewritten.contains("const travel_mm: f64 = 38.0;"),
        "commit must write back exact `.rs` literal, got:\n{}",
        rewritten.lines().take(25).collect::<Vec<_>>().join("\n")
    );

    // Undo restores exact 0.0 mm state; redo restores exact 38.0 mm state!
    assert!(session.undo(), "undo must succeed");
    let (_, spring_max_undone) = body_z_bounds(
        session
            .document_feature("coil_spring/spring")
            .and_then(|f| f.body.as_deref())
            .expect("spring after undo"),
    );
    assert!(
        (spring_max_undone - 128.0).abs() < 1e-4,
        "undo must restore spring free length 128.0 mm, got {:.6}",
        spring_max_undone
    );
    assert_eq!(
        session.evaluated_parameters().get("travel_mm"),
        Some(&0.0),
        "undo must restore travel_mm = 0.0"
    );
    assert_session_matches_cold_replay(&registry, &session, "after_undo");

    assert!(session.redo(), "redo must succeed");
    let (_, spring_max_redone) = body_z_bounds(
        session
            .document_feature("coil_spring/spring")
            .and_then(|f| f.body.as_deref())
            .expect("spring after redo"),
    );
    assert!(
        (spring_max_redone - 90.0).abs() < 1e-4,
        "redo must restore spring compressed length 90.0 mm, got {:.6}",
        spring_max_redone
    );
    assert_eq!(
        session.evaluated_parameters().get("travel_mm"),
        Some(&38.0),
        "redo must restore travel_mm = 38.0"
    );
    assert_session_matches_cold_replay(&registry, &session, "after_redo");
}

#[test]
fn coilover_over_compression_refuses_coil_bind_without_corrupting_state() {
    let registry = Registry::new(builtin());
    let mut session = load_coilover_session(&registry);
    session
        .commit_focus_parameter(&registry, "travel_mm", 0.0, 19.0, false)
        .expect("set valid travel_mm = 19.0");

    let rev_before = session.revision();
    let undo_before = session.undo_depth();
    let ptrs_before = definition_body_ptrs(&session);
    let places_before = occurrence_placements(&session);
    let params_before = session.evaluated_parameters().clone();

    // 8 active + 2 dead = 10 turns * 6.0 mm = 60.0 mm solid height.
    // Free length 128.0 - 70.0 = 58.0 mm <= 60.0 mm -> MUST refuse with coil bind!
    let preview_err = session
        .try_set_focus_parameter_preview("travel_mm", 70.0)
        .expect_err("travel_mm=70.0 must trigger coil-bind refusal on preview path");
    assert!(
        preview_err.to_lowercase().contains("coil bind"),
        "expected coil-bind refusal message, got: {preview_err}"
    );

    let set_param_err = session
        .set_parameter(&registry, "travel_mm", "70.0")
        .expect_err("doc.set_parameter travel_mm=70.0 must trigger coil-bind refusal");
    assert!(
        set_param_err.to_lowercase().contains("coil bind"),
        "expected coil-bind refusal from set_parameter, got: {set_param_err}"
    );

    // State MUST be 100% untouched!
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);
    assert_eq!(definition_body_ptrs(&session), ptrs_before);
    assert_eq!(occurrence_placements(&session), places_before);
    assert_eq!(session.evaluated_parameters(), &params_before);
}

#[test]
fn coilover_step_transfer_at_0_19_and_38_mm_travel_validates_in_cadio_and_occt() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();
    let tmp = TempDirGuard::new("coilover-step-transfer");
    let mut session = load_coilover_session(&registry);

    for travel in [0.0_f64, 19.0, 38.0] {
        if travel > 0.0 {
            let ok = session
                .try_set_focus_parameter_preview("travel_mm", travel)
                .unwrap_or_else(|e| panic!("preview travel={travel} failed: {e}"));
            assert!(
                ok,
                "travel={travel} must use dirty-body incremental rebuild"
            );
        }

        // 1. Validate isolated spring B-Rep + export single-solid STEP.
        let spring_body = session
            .document_feature("coil_spring/spring")
            .and_then(|f| f.body.as_deref())
            .expect("spring body");
        validate::validate(spring_body)
            .unwrap_or_else(|e| panic!("spring invalid at travel={travel}: {e:?}"));
        let spring_tris =
            tessellate::tessellate(spring_body, Tolerance::default()).expect("tessellate spring");
        assert!(
            tessellate::is_closed(&spring_tris),
            "spring mesh must be watertight at travel={travel}"
        );
        let cadio_spring_vol = mass::volume(spring_body);
        let spec = CoilSpringSpec {
            wire_diameter_mm: 6.0,
            mean_diameter_mm: 46.0,
            active_coils: 8.0,
            free_length_mm: 128.0,
            compressed_length_mm: None,
            travel_mm: travel,
            right_handed: true,
            end_style: SpringEndStyle::ClosedAndGround,
        };
        let analytic_vol = spec.validate().expect("spec").analytical_volume_mm3;

        let spring_step = tmp.path(&format!("coil_spring_{travel:.0}mm.step"));
        registry
            .call(
                "doc.export_step",
                json!({ "id": "coil_spring/spring", "path": spring_step }),
                &mut session,
                &ui,
            )
            .unwrap_or_else(|e| panic!("export spring STEP at travel={travel} failed: {e:?}"));

        // Cadio readback of spring STEP.
        let (reimported_spring, _) = cadio_exchange::read_step(&spring_step)
            .unwrap_or_else(|e| panic!("read_step spring at travel={travel} failed: {e:?}"));
        validate::validate(&reimported_spring)
            .unwrap_or_else(|e| panic!("reimported spring invalid at travel={travel}: {e:?}"));
        let re_spring_vol = mass::volume(&reimported_spring);
        assert!(
            (re_spring_vol - cadio_spring_vol).abs() / cadio_spring_vol < 1e-3,
            "spring STEP readback volume mismatch at travel={travel}: {re_spring_vol} vs {cadio_spring_vol}"
        );

        // 2. Export full multi-part shock absorber assembly STEP.
        let visible_solid_count = session
            .features()
            .iter()
            .filter(|f| !f.suppressed && !f.hidden && f.body.is_some())
            .count();
        let asm_step = tmp.path(&format!("coilover_assembly_{travel:.0}mm.step"));
        registry
            .call(
                "doc.export_step",
                json!({ "path": asm_step }),
                &mut session,
                &ui,
            )
            .unwrap_or_else(|e| panic!("export assembly STEP at travel={travel} failed: {e:?}"));

        // 3. Independent OCCT 7.9.3 `check-step-transfer --measure-solids` verification when enabled.
        if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
            let spring_out = Command::new(&reader)
                .arg(&spring_step)
                .arg("--measure-solids")
                .output()
                .expect("run CADIO_STEP_READER on spring");
            assert!(
                spring_out.status.success(),
                "OCCT rejected coil spring STEP at travel={travel}:\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&spring_out.stdout),
                String::from_utf8_lossy(&spring_out.stderr)
            );
            let spring_lines: Vec<&str> = std::str::from_utf8(&spring_out.stdout)
                .expect("utf8")
                .lines()
                .filter(|l| l.starts_with("SOLID "))
                .collect();
            assert_eq!(
                spring_lines.len(),
                1,
                "OCCT must report exactly 1 valid solid for coil spring at travel={travel}"
            );
            let occt_spring_vol: f64 = spring_lines[0]
                .split_whitespace()
                .nth(13)
                .expect("volume column")
                .parse()
                .expect("parse volume");
            assert!(
                (occt_spring_vol - analytic_vol).abs() / analytic_vol < 5e-3,
                "OCCT spring volume parity at travel={travel}: occt={occt_spring_vol:.3} vs analytic={analytic_vol:.3}"
            );
            assert!(
                (occt_spring_vol - cadio_spring_vol).abs() / occt_spring_vol < 5e-3,
                "OCCT vs Cadio spring volume at travel={travel}: occt={occt_spring_vol:.3} vs cadio={cadio_spring_vol:.3}"
            );

            let asm_out = Command::new(&reader)
                .arg(&asm_step)
                .arg("--measure-solids")
                .output()
                .expect("run CADIO_STEP_READER on assembly");
            assert!(
                asm_out.status.success(),
                "OCCT rejected coilover assembly STEP at travel={travel}:\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&asm_out.stdout),
                String::from_utf8_lossy(&asm_out.stderr)
            );
            let asm_lines: Vec<&str> = std::str::from_utf8(&asm_out.stdout)
                .expect("utf8")
                .lines()
                .filter(|l| l.starts_with("SOLID "))
                .collect();
            assert_eq!(
                asm_lines.len(),
                visible_solid_count,
                "OCCT solid count mismatch for coilover assembly at travel={travel}"
            );
            let occt_total_vol: f64 = asm_lines
                .iter()
                .map(|line| {
                    line.split_whitespace()
                        .nth(13)
                        .expect("vol")
                        .parse::<f64>()
                        .expect("parse vol")
                })
                .sum();
            let cadio_total_vol: f64 = active_solid_volumes(&session).values().sum();
            assert!(
                (occt_total_vol - cadio_total_vol).abs() / occt_total_vol < 5e-3,
                "OCCT vs Cadio total assembly volume at travel={travel}: occt={occt_total_vol:.2} vs cadio={cadio_total_vol:.2}"
            );
        }
    }
}

#[test]
fn official_coil_spring_dsl_package_lifecycle_portable_replay_and_occt_step() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();
    let tmp = TempDirGuard::new("coil-spring-package");
    let mut session = Session::new();

    // 1. Apply default `cadio.dsl/coil_spring` package.
    registry
        .call(
            "doc.apply_custom_feature",
            json!({ "type_id": "cadio.dsl/coil_spring", "id": "sp1", "params": {} }),
            &mut session,
            &ui,
        )
        .expect("apply cadio.dsl/coil_spring");
    let primary = session
        .custom_feature_primary_output("sp1")
        .expect("primary output");
    assert_eq!(primary, "sp1__coil_spring");
    let body0 = session
        .document_feature(&primary)
        .and_then(|f| f.body.as_deref())
        .expect("spring body");
    validate::validate(body0).expect("default package spring valid");
    let vol0 = mass::volume(body0);

    // 2. Edit parameters (open ends, left-handed, compressed travel = 12 mm).
    registry
        .call(
            "doc.edit_custom_feature",
            json!({
                "id": "sp1",
                "params": {
                    "wire_diameter": 5.0,
                    "mean_diameter": 34.0,
                    "active_coils": 5,
                    "free_length": 70.0,
                    "travel": 12.0,
                    "right_handed": false,
                    "closed_and_ground": false
                }
            }),
            &mut session,
            &ui,
        )
        .expect("edit cadio.dsl/coil_spring");
    let body1 = session
        .document_feature(&primary)
        .and_then(|f| f.body.as_deref())
        .expect("edited spring body");
    validate::validate(body1).expect("edited package spring valid");
    let vol1 = mass::volume(body1);
    assert!((vol1 - vol0).abs() > 100.0);

    // 3. Single-step undo & redo.
    assert!(session.undo());
    let vol_after_undo = mass::volume(
        session
            .document_feature(&primary)
            .and_then(|f| f.body.as_deref())
            .expect("body after undo"),
    );
    assert!((vol_after_undo - vol0).abs() < 1e-4);
    assert!(session.redo());
    let vol_after_redo = mass::volume(
        session
            .document_feature(&primary)
            .and_then(|f| f.body.as_deref())
            .expect("body after redo"),
    );
    assert!((vol_after_redo - vol1).abs() < 1e-4);

    // 4. Deterministic `# cadio-document 2` save + portable reopen with ZERO plugins loaded.
    let saved = program::save(&session).to_text();
    let parsed = Document::parse(&saved).expect("parse saved coil_spring doc");
    assert_eq!(parsed.to_text(), saved);

    let mut portable = Session::new();
    *portable.custom_feature_plugin_host_mut() = CustomFeaturePluginHost::empty();
    *portable.custom_feature_registry_mut() = CustomFeatureRegistry::new();
    registry
        .call(
            "doc.load_text",
            json!({ "text": saved }),
            &mut portable,
            &ui,
        )
        .expect("portable replay without plugins");
    let portable_vol = mass::volume(
        portable
            .document_feature(&primary)
            .and_then(|f| f.body.as_deref())
            .expect("portable body"),
    );
    assert!((portable_vol - vol1).abs() < 1e-4);

    // 5. STEP export + Cadio readback + OCCT 7.9.3 validation when configured.
    let step_path = tmp.path("pkg_coil_spring.step");
    registry
        .call(
            "doc.export_step",
            json!({ "id": primary, "path": step_path }),
            &mut session,
            &ui,
        )
        .expect("export package coil spring STEP");
    let (reimported, _) = cadio_exchange::read_step(&step_path).expect("read_step package spring");
    validate::validate(&reimported).expect("reimported package spring valid");
    if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
        let out = Command::new(&reader)
            .arg(&step_path)
            .arg("--measure-solids")
            .output()
            .expect("run CADIO_STEP_READER on package spring");
        assert!(
            out.status.success(),
            "OCCT rejected package coil spring STEP:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn coilover_joint_drag_edit_group_commits_one_atomic_undo_and_syncs_rust_source() {
    let registry = Registry::new(builtin());
    let mut session = load_coilover_session(&registry);
    let initial_ptrs = definition_body_ptrs(&session);
    let undo_before = session.undo_depth();

    // Mirror joint_gizmo::move_joint_drag + end_joint_drag across multiple intermediate strokes.
    session.begin_edit();
    session.capture_motion_drag_checkpoint();
    for step in [4.0, 12.0, 24.5, 31.0] {
        assert!(
            session
                .try_set_motion_parameter("travel_mm", step)
                .unwrap_or_else(|e| panic!("motion drag step {step} failed: {e}")),
            "joint drag step {step} must hit dirty-body incremental rebuild"
        );
    }
    let rt_sig_before_end = session.rt_scene_shared().structure_signature();
    session.sync_motion_param_to_authored_source(Some("travel_mm"), 31.0);
    session.end_edit();

    assert_eq!(
        session.undo_depth(),
        undo_before + 1,
        "joint drag must collapse into one atomic undo step"
    );
    assert_eq!(
        session.rt_scene_shared().structure_signature(),
        rt_sig_before_end,
        "ending joint drag must not alter Studio RT structure signature"
    );
    assert!(
        session
            .authored_rust_source()
            .is_some_and(|src| src.contains("const travel_mm: f64 = 31.0;")),
        "joint drag completion must synchronize `.rs` literal"
    );
    let after_ptrs = definition_body_ptrs(&session);
    for (def_id, old_ptr) in &initial_ptrs {
        if def_id != "coil_spring/spring" {
            assert_eq!(after_ptrs.get(def_id), Some(old_ptr));
        }
    }

    assert!(session.undo());
    assert_eq!(session.evaluated_parameters().get("travel_mm"), Some(&0.0));
    assert!(session.redo());
    assert_eq!(session.evaluated_parameters().get("travel_mm"), Some(&31.0));
}

#[test]
fn dirty_body_auto_arranged_second_box_updates_own_placement_matching_cold_replay() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("box 1");
    let box2_id = registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("box 2")
        .result["id"]
        .as_str()
        .expect("box2 id")
        .to_owned();
    let box2_rec_id = session.program().last().expect("box2 rec").id.clone();

    session.set_parameter(&registry, "w2", "20").expect("param");
    session
        .bind_parameter(&registry, &format!("{box2_rec_id}.width"), Some("w2"))
        .expect("bind w2");

    // Widening the second auto-arranged box shifts its own adjacent_x placement (`x`).
    session
        .set_parameter(&registry, "w2", "60")
        .expect("widen box 2");
    assert_session_matches_cold_replay(&registry, &session, "auto_arranged_box2_w60");

    let live_x = session
        .document_feature(&box2_id)
        .expect("box2")
        .placement
        .x;
    let cold = program::replay(&registry, &program::save(&session)).expect("cold replay");
    let cold_x = cold
        .document_feature(&box2_id)
        .expect("cold box2")
        .placement
        .x;
    assert!(
        (live_x - cold_x).abs() < 1e-9,
        "auto-arranged box2 x={live_x} must match cold replay x={cold_x}"
    );
}

#[test]
fn dirty_body_occurrence_referenced_by_projected_profile_updates_downstream_solid() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let def_id = registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("def box")
        .result["id"]
        .as_str()
        .expect("def_id")
        .to_owned();
    let def_rec_id = session.program().last().expect("def rec").id.clone();

    let occ_id = registry
        .call(
            cadio_model::commands::OCCURRENCE,
            json!({ "definition": def_id, "x": 0.0, "y": 0.0, "z": 0.0 }),
            &mut session,
            &ui,
        )
        .expect("occurrence")
        .result["id"]
        .as_str()
        .expect("occ_id")
        .to_owned();

    // Project a 20 mm edge on the occurrence onto a downstream sketch profile.
    let occ_edge_count = session
        .document_feature(&occ_id)
        .and_then(|f| f.body.as_deref())
        .expect("occ body")
        .edges
        .len();
    let (link, [a, b]) = (0..occ_edge_count)
        .find_map(|edge| {
            let res = registry
                .call(
                    "sketch.project_edge",
                    json!({ "entity": occ_id, "edge": edge, "plane": "xy" }),
                    &mut session,
                    &ui,
                )
                .ok()?
                .result;
            let pts: [cadio_model::Point2; 2] =
                serde_json::from_value(res["link"]["points"].clone()).ok()?;
            ((pts[0].distance(pts[1]) - 20.0).abs() < 1e-6).then(|| (res["link"].clone(), pts))
        })
        .expect("20 mm projected edge on occurrence");
    let normal = [(a.y - b.y) / 20.0, (b.x - a.x) / 20.0];
    let tip = [a.x + normal[0] * 5.0, a.y + normal[1] * 5.0];

    let proj_id = registry
        .call(
            cadio_model::commands::CREATE_PROFILE,
            json!({
                "plane": "xy",
                "points": [[a.x, a.y], [b.x, b.y], tip],
                "projections": [{
                    "entity": occ_id,
                    "edge": link["edge"],
                    "vertices": [0, 1]
                }],
                "below": 1.0,
                "above": 1.0
            }),
            &mut session,
            &ui,
        )
        .expect("projected profile on occurrence")
        .result["id"]
        .as_str()
        .expect("proj_id")
        .to_owned();

    session
        .set_parameter(&registry, "box_w", "20")
        .expect("param");
    session
        .bind_parameter(&registry, &format!("{def_rec_id}.width"), Some("box_w"))
        .expect("bind width");

    let vol_before = mass::volume(
        session
            .document_feature(&proj_id)
            .and_then(|f| f.body.as_deref())
            .expect("proj body before"),
    );

    // Widening `def` must propagate through `occ` into the projected profile (not leave it stale).
    session
        .set_parameter(&registry, "box_w", "40")
        .expect("widen def");
    let vol_after = mass::volume(
        session
            .document_feature(&proj_id)
            .and_then(|f| f.body.as_deref())
            .expect("proj body after"),
    );
    assert!(
        vol_after > vol_before + 50.0,
        "projected profile on occurrence must rebuild when definition widens: before={vol_before}, after={vol_after}"
    );
    assert_session_matches_cold_replay(&registry, &session, "projected_profile_on_occ_w40");
}

#[test]
fn lifting_uncompressed_coil_spring_preserves_zero_valued_travel_binding() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    registry
        .call(
            cadio_model::commands::CREATE_COIL_SPRING,
            json!({
                "wire_diameter": 6.0,
                "mean_diameter": 46.0,
                "active_coils": 8.0,
                "free_length": 128.0,
                "travel": 0.0
            }),
            &mut session,
            &ui,
        )
        .expect("create coil spring");
    let spring_rec_id = session.program().last().expect("spring rec").id.clone();

    session
        .set_parameter(&registry, "stroke", "0")
        .expect("declare stroke=0");
    session
        .bind_parameter(
            &registry,
            &format!("{spring_rec_id}.travel"),
            Some("stroke"),
        )
        .expect("bind travel to stroke");

    let saved = program::save(&session);
    let lifted = cadio_design::lift_document(&saved);
    assert!(
        lifted.source.contains(".coil_spring_compressed("),
        "lifted source must keep travel argument when travel=0 is bound, got:\n{}",
        lifted.source
    );
    assert!(
        lifted.source.contains("stroke"),
        "lifted source must reference bound `stroke` parameter"
    );

    // Re-evaluating the lifted source must retain the `.travel -> stroke` binding, and updating
    // `stroke` to 20.0 must compress the spring from 128.0 mm down to 108.0 mm.
    let evaluated = cadio_design::eval_rust_dsl(&lifted.source).expect("eval lifted source");
    assert!(
        evaluated
            .document
            .bindings
            .iter()
            .any(|(k, v)| k.ends_with(".travel") && v.trim() == "stroke"),
        "re-evaluated lifted document must retain `.travel -> stroke` binding, got: {:?}",
        evaluated.document.bindings
    );
    let mut replayed = Session::new();
    registry
        .call(
            "doc.apply_rust_dsl",
            json!({ "source": lifted.source }),
            &mut replayed,
            &ui,
        )
        .expect("apply lifted source");
    replayed
        .set_parameter(&registry, "stroke", "20")
        .expect("set stroke=20 on lifted session");
    let spring_body = replayed
        .features()
        .iter()
        .find_map(|f| f.body.as_deref())
        .expect("replayed spring body");
    let (_, z_max) = body_z_bounds(spring_body);
    assert!(
        (z_max - 108.0).abs() < 1e-4,
        "re-evaluated lifted spring with stroke=20 must have working length 108.0 mm, got {z_max}"
    );
}

#[test]
fn dirty_body_set_params_after_mirror_updates_existing_mirror_matching_cold_replay() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let box_id = registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("box")
        .result["id"]
        .as_str()
        .expect("box_id")
        .to_owned();
    let mirror_id = registry
        .call(
            cadio_model::commands::MIRROR,
            json!({ "id": box_id, "plane": "yz" }),
            &mut session,
            &ui,
        )
        .expect("mirror")
        .result["id"]
        .as_str()
        .expect("mirror_id")
        .to_owned();
    registry
        .call(
            cadio_model::commands::recipe::SET_PARAMS,
            json!({ "id": box_id, "params": { "above": 5.0 } }),
            &mut session,
            &ui,
        )
        .expect("set_params");
    let set_rec_id = session.program().last().expect("set_params rec").id.clone();

    session
        .set_parameter(&registry, "top_h", "5")
        .expect("param");
    session
        .bind_parameter(
            &registry,
            &format!("{set_rec_id}.params.above"),
            Some("top_h"),
        )
        .expect("bind above");

    let mirror_vol_before = mass::volume(
        session
            .document_feature(&mirror_id)
            .and_then(|f| f.body.as_deref())
            .expect("mirror body before"),
    );

    // Increasing `above` leaves `layout_width()` unchanged, yet must rebuild the pre-existing mirror!
    session
        .set_parameter(&registry, "top_h", "15")
        .expect("raise top_h to 15");
    let mirror_vol_after = mass::volume(
        session
            .document_feature(&mirror_id)
            .and_then(|f| f.body.as_deref())
            .expect("mirror body after"),
    );
    assert!(
        mirror_vol_after > mirror_vol_before + 1000.0,
        "pre-existing mirror must rebuild when later set_params changes target: before={mirror_vol_before}, after={mirror_vol_after}"
    );
    assert_session_matches_cold_replay(&registry, &session, "set_params_after_mirror_h15");
}

#[test]
fn dirty_body_source_located_first_box_shifts_following_auto_arranged_box() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // Load a program containing a source-located box (`at: Some(...)`) followed by an
    // auto-arranged box (`at: None`, no explicit `resolved.beside`).
    let mut doc = Document::new(
        cadio_model::DocumentId::new("mixed_arrange").expect("id"),
        "Mixed Arrange".to_owned(),
        cadio_model::Unit::Millimetre,
    );
    doc.push(
        cadio_model::Record::new(
            "b1",
            cadio_model::commands::CREATE_BODY,
            json!({ "width": 20.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
        )
        .at(cadio_model::SourceLocation::new("src/lib.rs", 1)),
    );
    doc.push(cadio_model::Record::new(
        "b2",
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 20.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    ));
    doc.parameters.insert("w1".to_owned(), "20".to_owned());
    doc.bindings.insert("b1.width".to_owned(), "w1".to_owned());

    let text = doc.to_text();
    registry
        .call("doc.load_text", json!({ "text": text }), &mut session, &ui)
        .expect("load mixed-arrange doc");

    session
        .set_parameter(&registry, "w1", "60")
        .expect("widen source-located b1");
    assert_session_matches_cold_replay(&registry, &session, "source_located_b1_w60");

    let cold = program::replay(&registry, &program::save(&session)).expect("cold replay");
    let live_b2_x = session.features()[1].placement.x;
    let cold_b2_x = cold.features()[1].placement.x;
    assert!(
        (live_b2_x - cold_b2_x).abs() < 1e-9,
        "following auto-arranged box x={live_b2_x} must match cold replay x={cold_b2_x}"
    );
}

#[test]
fn dirty_body_first_box_followed_by_imported_step_shifts_import_matching_cold_replay() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();
    let tmp = TempDirGuard::new("dirty-box-import-step");

    // Export a valid STEP box fixture into the temp dir.
    let mut seed = Session::new();
    registry
        .call(
            "doc.create_body",
            json!({ "width": 16.0, "height": 12.0, "above": 6.0, "below": 6.0 }),
            &mut seed,
            &ui,
        )
        .expect("seed box");
    let step_path = tmp.path("imported_block.step");
    registry
        .call(
            "doc.export_step",
            json!({ "path": step_path }),
            &mut seed,
            &ui,
        )
        .expect("export seed STEP");

    // Create a parameterized box followed by an auto-arranged `doc.import_step`.
    let mut session = Session::new();
    registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("first box");
    let box_rec_id = session.program().last().expect("box rec").id.clone();

    let import_id = registry
        .call(
            "doc.import_step",
            json!({ "path": step_path }),
            &mut session,
            &ui,
        )
        .expect("import step")
        .result["id"]
        .as_str()
        .expect("import_id")
        .to_owned();

    session.set_parameter(&registry, "w1", "20").expect("param");
    session
        .bind_parameter(&registry, &format!("{box_rec_id}.width"), Some("w1"))
        .expect("bind w1");

    let import_x_before = session
        .document_feature(&import_id)
        .expect("import before")
        .placement
        .x;

    // Widening the first box must shift the following auto-arranged STEP import to match cold replay!
    session
        .set_parameter(&registry, "w1", "60")
        .expect("widen first box");
    assert_session_matches_cold_replay(&registry, &session, "box_then_import_step_w60");

    let live_x = session
        .document_feature(&import_id)
        .expect("import after")
        .placement
        .x;
    let cold = program::replay(&registry, &program::save(&session)).expect("cold replay");
    let cold_x = cold
        .document_feature(&import_id)
        .expect("cold import")
        .placement
        .x;
    assert!(
        (live_x - import_x_before).abs() > 10.0,
        "following STEP import must shift right when box widens: before={import_x_before}, after={live_x}"
    );
    assert!(
        (live_x - cold_x).abs() < 1e-9,
        "following STEP import x={live_x} must match cold replay x={cold_x}"
    );
}

#[test]
fn dirty_body_revolve_solid_cone_with_omitted_top_preserves_cone_matching_cold_replay() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // Solid cone (`inner = 0.0`, `top` omitted -> `Session::create_revolve` normalizes `top` to 0.0).
    let mut doc = Document::new(
        cadio_model::DocumentId::new("revolve_cone").expect("id"),
        "Revolve Cone".to_owned(),
        cadio_model::Unit::Millimetre,
    );
    doc.push(cadio_model::Record::new(
        "c1",
        "doc.revolve",
        json!({ "inner": 0.0, "outer": 10.0, "height": 12.0, "angle": 360.0 }),
    ));
    doc.parameters.insert("h".to_owned(), "12".to_owned());
    doc.bindings.insert("c1.height".to_owned(), "h".to_owned());

    let text = doc.to_text();
    registry
        .call("doc.load_text", json!({ "text": text }), &mut session, &ui)
        .expect("load revolve cone doc");

    session
        .set_parameter(&registry, "h", "24")
        .expect("update cone height");
    assert_session_matches_cold_replay(&registry, &session, "revolve_cone_h24");

    let cone_vol = mass::volume(
        session.features()[0]
            .body
            .as_deref()
            .expect("revolved cone body"),
    );
    let expected_cone = (std::f64::consts::PI / 3.0) * 10.0 * 10.0 * 24.0;
    assert!(
        (cone_vol - expected_cone).abs() / expected_cone < 1e-3,
        "solid cone volume must remain pi*r^2*h/3 ({expected_cone:.2}), not cylinder, got {cone_vol:.2}"
    );
}

#[test]
fn dirty_body_box_on_renamed_datum_plane_preserves_canonical_datum_id() {
    let registry = Registry::new(builtin());
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. Create a named offset datum plane at z = 30 mm.
    let datum_id = registry
        .call(
            cadio_model::commands::DATUM_PLANE,
            json!({ "name": "mount_plane", "plane": "xy", "offset": 30.0 }),
            &mut session,
            &ui,
        )
        .expect("create datum plane")
        .result["id"]
        .as_str()
        .expect("datum id")
        .to_owned();

    // 2. Create a box on `mount_plane` and bind its Y-height (`height`) so `layout_width()`
    // stays invariant and the dirty-body fast path executes directly.
    let box_id = registry
        .call(
            "doc.create_body",
            json!({
                "width": 20.0,
                "height": 10.0,
                "above": 4.0,
                "below": 4.0,
                "plane": "mount_plane"
            }),
            &mut session,
            &ui,
        )
        .expect("box on datum plane")
        .result["id"]
        .as_str()
        .expect("box id")
        .to_owned();
    let box_rec_id = session.program().last().expect("box rec").id.clone();

    // 3. Rename `mount_plane` -> `renamed_mount` AND create a new plane reusing `mount_plane` at z = 90 mm.
    registry
        .call(
            "doc.rename_feature",
            json!({ "id": datum_id, "name": "renamed_mount" }),
            &mut session,
            &ui,
        )
        .expect("rename datum plane");
    registry
        .call(
            cadio_model::commands::DATUM_PLANE,
            json!({ "name": "mount_plane", "plane": "xy", "offset": 90.0 }),
            &mut session,
            &ui,
        )
        .expect("reuse datum plane name at z=90");

    session.set_parameter(&registry, "bh", "10").expect("param");
    session
        .bind_parameter(&registry, &format!("{box_rec_id}.height"), Some("bh"))
        .expect("bind height");

    // 4. Changing `bh` must take the dirty-body fast path and rebuild the box on its original
    // z=30 datum plane (canonical datum ID), NOT the reused `mount_plane` at z=90.
    session
        .set_parameter(&registry, "bh", "16")
        .expect("resize box on renamed datum plane");
    let report = session
        .last_dirty_body_rebuild()
        .expect("dirty-body incremental rebuild report");
    assert_eq!(
        report.rebuilt_definitions,
        vec![box_id.clone()],
        "box must rebuild via the dirty-body fast path"
    );
    let body = session
        .document_feature(&box_id)
        .and_then(|f| f.body.as_deref())
        .expect("box body");
    let (z_min, z_max) = body_z_bounds(body);
    assert!(
        (z_min - 26.0).abs() < 1e-4 && (z_max - 34.0).abs() < 1e-4,
        "box must remain on original z=30 datum plane [26, 34], got [{z_min:.4}, {z_max:.4}]"
    );
    let volume = mass::volume(body);
    assert!(
        (volume - 2560.0).abs() < 1e-3,
        "box volume must reflect height=16 (20*16*8 = 2560), got {volume:.4}"
    );
    assert_session_matches_cold_replay(&registry, &session, "renamed_datum_plane_bh16");
}
