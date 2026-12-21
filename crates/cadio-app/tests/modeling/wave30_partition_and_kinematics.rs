//! Wave 30 integration tests:
//! (a) `doc.partition` across solid+sheet and multi-solid (`AllVolumes`, `KeepOrigins`,
//!     `split_cells`), undo/redo, `.cadio` save/open replay, `observe.brep_scope` lineage check,
//!     and structured refusals.
//! (b) `observe.kinematic_sweep` read-only invariant, positive-clearance sweep, colliding
//!     trajectory detection (`has_clash == true`, positive `overlap_volume`), and grounded/invalid
//!     target refusals.
//! (c) `cadio-design` `partition`, `fillet_variable_edges`, and `fillet_chordal` evaluation and
//!     lossless lift round-trip through the app driver/DSL.

use std::collections::BTreeSet;

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_kernel::mass;
use cadio_model::BodyKind;
use serde_json::{Value, json};

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn dispatch(registry: &Registry, session: &mut Session, id: &str, params: Value) -> Value {
    registry
        .call(id, params, session, &UiSnapshot::default())
        .unwrap_or_else(|err| panic!("`{id}` failed: {err}"))
        .result
}

fn flat_sheet_patch(u_offset: f64) -> Value {
    json!({
        "degree_u": 1,
        "degree_v": 1,
        "control": [
            [
                [u_offset, -8.0, 0.0],
                [u_offset, 8.0, 0.0],
            ],
            [
                [u_offset + 10.0, -8.0, 0.0],
                [u_offset + 10.0, 8.0, 0.0],
            ]
        ],
        "weights": [[1.0, 1.0], [1.0, 1.0]],
        "knots_u": [0.0, 0.0, 1.0, 1.0],
        "knots_v": [0.0, 0.0, 1.0, 1.0],
    })
}

#[test]
fn doc_partition_multi_solid_and_solid_sheet_undo_redo_save_open_and_lineage() {
    let registry = strict_registry();
    let mut session = Session::new();

    // 1. Multi-solid partition (`split_cells: true` and `KeepOrigins`), undo/redo, and BRepScope.
    let box_a = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "box_a", "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    let a_id = box_a["id"].as_str().expect("box_a id").to_owned();

    let box_b = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "box_b", "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    let b_id = box_b["id"].as_str().expect("box_b id").to_owned();
    dispatch(
        &registry,
        &mut session,
        "doc.place",
        json!({ "id": b_id, "x": 5.0, "y": 0.0, "z": 0.0 }),
    );

    let split_res = dispatch(
        &registry,
        &mut session,
        "doc.partition",
        json!({
            "bodies": [a_id, b_id],
            "keep": "all_volumes",
            "split_cells": true
        }),
    );
    let created_features = split_res["features"].as_array().expect("features array");
    assert!(
        created_features.len() >= 2,
        "split_cells should emit multiple cells: {split_res:?}"
    );
    let first_cell_id = split_res["id"].as_str().expect("first cell id").to_owned();

    // Source features are suppressed; created cells are active.
    assert!(
        session
            .features()
            .iter()
            .filter(|f| f.id == a_id || f.id == b_id)
            .all(|f| f.suppressed)
    );

    // BRepScope lineage recorded for created cell(s).
    let scope = dispatch(
        &registry,
        &mut session,
        "observe.brep_scope",
        json!({ "feature": first_cell_id }),
    );
    let scope_features = scope["features"].as_array().expect("scope features");
    assert_eq!(scope_features.len(), 1);
    assert_eq!(scope_features[0]["feature"], json!(first_cell_id));
    assert!(scope_features[0]["steps"].as_u64().unwrap_or(0) >= 1);

    // Single-step undo restores the source features and removes the partition cells.
    dispatch(&registry, &mut session, "doc.undo", json!({}));
    assert!(
        session
            .features()
            .iter()
            .filter(|f| f.id == a_id || f.id == b_id)
            .all(|f| !f.suppressed)
    );
    assert!(
        !session.features().iter().any(|f| f.id == first_cell_id),
        "undo should remove partitioned cell feature"
    );

    // Redo restores the partition cells.
    dispatch(&registry, &mut session, "doc.redo", json!({}));
    assert!(
        session.features().iter().any(|f| f.id == first_cell_id),
        "redo should restore partitioned cell feature"
    );

    // Save `.cadio` text, reload, and replay; verify identical feature set.
    let cadio_path = std::env::temp_dir().join(format!(
        "cadio_wave30_partition_{}.cadio",
        std::process::id()
    ));
    let saved_doc = program::save(&session);
    std::fs::write(&cadio_path, saved_doc.to_text()).expect("write .cadio");
    let decoded =
        cadio_model::Document::parse(&std::fs::read_to_string(&cadio_path).expect("read .cadio"))
            .expect("parse .cadio");
    let _ = std::fs::remove_file(&cadio_path);
    let replayed = program::replay(&registry, &decoded).expect("program::replay");
    let orig_ids: BTreeSet<String> = session.features().iter().map(|f| f.id.clone()).collect();
    let replay_ids: BTreeSet<String> = replayed.features().iter().map(|f| f.id.clone()).collect();
    assert_eq!(orig_ids, replay_ids);

    // 2. Solid + sheet partition with `KeepOrigins` and `Sheets`.
    let mut mixed_session = Session::new();
    let solid = dispatch(
        &registry,
        &mut mixed_session,
        "doc.create_body",
        json!({ "name": "solid", "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    let solid_id = solid["id"].as_str().expect("solid id").to_owned();
    let sheet = dispatch(
        &registry,
        &mut mixed_session,
        "doc.concatenate_surfaces",
        json!({ "patches": [flat_sheet_patch(-5.0), flat_sheet_patch(5.0)], "continuity": "G1" }),
    );
    let sheet_id = sheet["id"].as_str().expect("sheet id").to_owned();
    assert_eq!(
        mixed_session
            .features()
            .iter()
            .find(|f| f.id == sheet_id)
            .and_then(|f| f.body.as_ref())
            .map(|b| b.kind),
        Some(BodyKind::Sheet)
    );

    let mixed_res = dispatch(
        &registry,
        &mut mixed_session,
        "doc.partition",
        json!({
            "bodies": [solid_id, sheet_id],
            "keep": { "keep_origins": { "indices": [0] } },
            "split_cells": false
        }),
    );
    let mixed_fid = mixed_res["id"].as_str().expect("mixed fid").to_owned();
    let mixed_body = mixed_session
        .features()
        .iter()
        .find(|f| f.id == mixed_fid)
        .and_then(|f| f.body.as_ref())
        .expect("mixed body");
    let volume = mass::volume(mixed_body);
    assert!(
        (volume - 1000.0).abs() < 1e-3,
        "expected solid volume ~1000 mm^3, got {volume}"
    );
}

#[test]
fn doc_partition_structured_refusals() {
    let registry = strict_registry();
    let mut session = Session::new();
    let box_a = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "a", "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    let a_id = box_a["id"].as_str().expect("a id").to_owned();

    let empty = registry.call(
        "doc.partition",
        json!({ "bodies": [], "keep": "all_volumes" }),
        &mut session,
        &UiSnapshot::default(),
    );
    assert!(empty.is_err(), "empty bodies must be refused");

    let dup = registry.call(
        "doc.partition",
        json!({ "bodies": [a_id, a_id], "keep": "all_volumes" }),
        &mut session,
        &UiSnapshot::default(),
    );
    assert!(dup.is_err(), "duplicate bodies must be refused");

    let missing = registry.call(
        "doc.partition",
        json!({ "bodies": [a_id, "missing"], "keep": "all_volumes" }),
        &mut session,
        &UiSnapshot::default(),
    );
    assert!(missing.is_err(), "unknown body must be refused");

    let bad_tol = registry.call(
        "doc.partition",
        json!({ "bodies": [a_id], "keep": "all_volumes", "fuzzy_tolerance": -0.1 }),
        &mut session,
        &UiSnapshot::default(),
    );
    assert!(bad_tol.is_err(), "negative fuzzy_tolerance must be refused");
}

#[test]
fn observe_kinematic_sweep_clearance_clash_read_only_and_refusals() {
    let registry = strict_registry();
    let mut session = Session::new();

    // Two 10x10x4 cubes (z in [-2..2]): rail grounded at origin, carriage concentric along Z.
    let rail = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "rail", "width": 10.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    );
    let carriage = dispatch(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "name": "carriage", "width": 10.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    );
    let rail_id = rail["id"].as_str().expect("rail id").to_owned();
    let carriage_id = carriage["id"].as_str().expect("carriage id").to_owned();
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "slide",
            "parent": { "entity": rail_id, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
            "child": { "entity": carriage_id, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
            "kind": { "kind": "concentric" }
        }),
    );

    let rev_before = session.revision();
    let dirty_before = session.is_dirty();
    let program_len_before = program::save(&session).program.len();

    // 1. Positive-clearance sweep (carriage z=6 => [4..8], rail [-2..2], clearance = 2.0).
    let clear_sweep = dispatch(
        &registry,
        &mut session,
        "observe.kinematic_sweep",
        json!({
            "target": carriage_id,
            "waypoints": [[0.0, 0.0, 6.0], [0.0, 0.0, 10.0]],
            "check_interference": true
        }),
    );
    assert_eq!(clear_sweep["converged"], json!(true));
    assert_eq!(clear_sweep["has_clash"], json!(false));
    assert!(clear_sweep["min_clearance"].as_f64().unwrap_or(0.0) > 1.5);

    // Read-only invariant verified.
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.is_dirty(), dirty_before);
    assert_eq!(program::save(&session).program.len(), program_len_before);

    // 2. Colliding trajectory sweep: moving carriage to z=1.0 overlaps rail [-2..2].
    let clash_sweep = dispatch(
        &registry,
        &mut session,
        "observe.kinematic_sweep",
        json!({
            "target": carriage_id,
            "waypoints": [[0.0, 0.0, 6.0], [0.0, 0.0, 1.0]],
            "check_interference": true
        }),
    );
    assert_eq!(clash_sweep["has_clash"], json!(true));
    let waypoints = clash_sweep["waypoints"].as_array().expect("waypoints");
    assert_eq!(waypoints.len(), 2);
    let pairs = waypoints[1]["colliding_pairs"]
        .as_array()
        .expect("colliding_pairs");
    assert!(!pairs.is_empty(), "expected colliding pair at z=1");
    assert!(pairs[0]["overlap_volume"].as_f64().unwrap_or(0.0) > 0.0);

    // 3. Grounded occurrence and invalid target refusals.
    let grounded_err = registry.call(
        "observe.kinematic_sweep",
        json!({ "target": rail_id, "waypoints": [[0.0, 0.0, 0.0]] }),
        &mut session,
        &UiSnapshot::default(),
    );
    assert!(grounded_err.is_err(), "grounded target must be refused");

    let missing_err = registry.call(
        "observe.kinematic_sweep",
        json!({ "target": "nonexistent", "waypoints": [[0.0, 0.0, 0.0]] }),
        &mut session,
        &UiSnapshot::default(),
    );
    assert!(missing_err.is_err(), "unknown target must be refused");

    assert_eq!(session.revision(), rev_before);
    assert_eq!(program::save(&session).program.len(), program_len_before);
}

#[test]
fn cadio_design_partition_and_advanced_fillets_eval_lift_and_replay() {
    use cadio_design::{Manifest, Part, emit, eval_rust_dsl, lift_document};
    use cadio_model::commands::{FilletRadiusLaw, PartitionKeepMode};

    let registry = strict_registry();
    let manifest = Manifest::parse("[project]\nunits = \"mm\"\n").expect("manifest");

    // 1. Partition DSL -> emit -> program::replay -> lift_document -> eval_rust_dsl.
    let part = Part::new("p")
        .box_("a", 10.0, 10.0, 5.0, 5.0)
        .box_("b", 10.0, 10.0, 5.0, 5.0)
        .partition("cells", ["a", "b"], PartitionKeepMode::AllVolumes);
    let doc = emit(&[part], &manifest);
    let replayed = program::replay(&registry, &doc).expect("replay partition design");
    assert!(
        replayed
            .features()
            .iter()
            .any(|f| f.id == "p/cells" && !f.suppressed),
        "replayed session should contain p/cells"
    );
    let lifted = lift_document(&doc);
    assert!(
        lifted
            .source
            .contains(".partition(\"cells\", [\"a\", \"b\"], PartitionKeepMode::AllVolumes)"),
        "unexpected lifted partition source:\n{}",
        lifted.source
    );
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval partition");
    assert_eq!(re_eval.document.program.len(), doc.program.len());

    // 2. fillet_variable_edges + fillet_chordal DSL -> emit -> lift_document -> eval_rust_dsl.
    let var_part = Part::new("v")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .fillet_variable_edges(
            "fv",
            "b",
            [0, 1],
            FilletRadiusLaw::Linear { r0: 0.5, r1: 1.5 },
        );
    let var_doc = emit(&[var_part], &manifest);
    let lifted_var = lift_document(&var_doc);
    assert!(
        lifted_var.source.contains(".fillet_variable_edges("),
        "unexpected lifted variable edges source:\n{}",
        lifted_var.source
    );
    let re_var = eval_rust_dsl(&lifted_var.source).expect("re-eval fillet_variable_edges");
    assert_eq!(re_var.document.program[1].params, var_doc.program[1].params);

    let chordal_part = Part::new("c")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .fillet_chordal("fc", "b", [0], 2.0);
    let chordal_doc = emit(&[chordal_part], &manifest);
    let lifted_chordal = lift_document(&chordal_doc);
    assert!(
        lifted_chordal
            .source
            .contains(".fillet_chordal(\"fc\", \"b\", [0], 2.0)"),
        "unexpected lifted chordal source:\n{}",
        lifted_chordal.source
    );
    let re_chordal = eval_rust_dsl(&lifted_chordal.source).expect("re-eval fillet_chordal");
    assert_eq!(
        re_chordal.document.program[1].params,
        chordal_doc.program[1].params
    );
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[test]
fn mounted_sweep_scrubs_and_plays_without_editing_the_assembly() {
    use crate::native::Mounted;
    use cadio_app::shell_nsh::state::Workbench;
    let mut ui = Mounted::new(Workbench::new());
    for name in ["rail", "carriage"] {
        ui.call(
            "doc.create_body",
            json!({"name":name,"width":10.,"height":10.,"below":2.,"above":2.}),
        )
        .unwrap();
    }
    ui.call("doc.mate",json!({"id":"slide","parent":{"entity":"f1","origin":[0,0,0],"normal":[0,0,1],"ref_axis":[1,0,0]},
        "child":{"entity":"f2","origin":[0,0,0],"normal":[0,0,1],"ref_axis":[1,0,0]},"kind":{"kind":"concentric"} })).unwrap();
    let before = ui.call("observe.document", json!({})).unwrap();
    ui.press("inspector:sweep:preset").unwrap();
    ui.press("inspector:sweep:preset").unwrap();
    ui.press("inspector:sweep:run").unwrap();
    assert!(ui.has("inspector:sweep:scrubber"));
    let at = |ui: &mut Mounted, name| ui.press(name).unwrap()["result"].clone();
    assert_eq!(at(&mut ui, "inspector:sweep:next")["index"], 1);
    let center = at(&mut ui, "inspector:sweep:next");
    assert_eq!(center["index"], 2);
    assert!(center["collisions"].as_u64().unwrap() > 0);
    let started = at(&mut ui, "inspector:sweep:play");
    assert_eq!(started["playing"], true);
    let first = format!("Waypoint {} / 5", started["index"].as_u64().unwrap() + 1);
    assert!(ui.text_count(&first) > 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while ui.text_count(&first) > 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(15));
        ui.frame();
    }
    assert_eq!(
        ui.text_count(&first),
        0,
        "the playback timer advanced the displayed pose"
    );
    assert_eq!(at(&mut ui, "inspector:sweep:play")["playing"], false);
    let h = ui.handle("inspector:sweep:scrubber");
    let n = ui.node("inspector:sweep:scrubber");
    ui.touch(n, nsh_core::TouchPhase::Start, h.x + h.width - 1., h.y + 2.);
    ui.touch(n, nsh_core::TouchPhase::End, h.x + h.width - 1., h.y + 2.);
    assert_eq!(at(&mut ui, "inspector:sweep:prev")["index"], 3);
    assert_eq!(
        ui.call("ui.escape", json!({})).unwrap()["escaped"],
        "kinematic_sweep"
    );
    assert!(!ui.has("inspector:sweep:scrubber"));
    let after = ui.call("observe.document", json!({})).unwrap();
    for k in ["revision", "undo_depth", "features", "dirty"] {
        assert_eq!(before[k], after[k], "{k}");
    }
}

#[test]
fn an_unmeasured_overlap_refuses_both_static_and_motion_clearance() {
    let registry = strict_registry();
    let mut session = Session::new();
    for major_radius in [20., 23.99999] {
        dispatch(
            &registry,
            &mut session,
            "doc.torus",
            json!({"major_radius":major_radius, "minor_radius":2.}),
        );
    }
    dispatch(
        &registry,
        &mut session,
        "doc.place",
        json!({"id":"f2","x":0.,"y":0.,"z":0.}),
    );
    let frame = |entity: &str| json!({"entity":entity,"origin":[0.,0.,0.],"normal":[0.,0.,1.],"ref_axis":[1.,0.,0.]});
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id":"slide","parent":frame("f1"),"child":frame("f2"),"kind":{"kind":"concentric"}
        }),
    );
    let before = session.revision();
    let lint = dispatch(
        &registry,
        &mut session,
        "observe.lint",
        json!({"include_contacts":true}),
    );
    assert_eq!(lint["clean"], false);
    assert_eq!(lint["contacts"][0]["state"], "UNVERIFIED");
    assert_eq!(lint["findings"][0]["code"], "contact_unverified");
    for (command, params) in [
        ("observe.clash", json!({})),
        (
            "observe.kinematic_sweep",
            json!({"target":"f2","waypoints":[[0.,0.,6.],[0.,0.,0.]],"check_interference":true}),
        ),
    ] {
        let error = registry
            .call(command, params, &mut session, &UiSnapshot::default())
            .expect_err("cannot certify clearance")
            .to_string();
        assert!(
            error.contains("f1") && error.contains("f2") && error.contains("interior overlap"),
            "{error}"
        );
        if command == "observe.kinematic_sweep" {
            assert!(error.contains("waypoint 2"), "{error}");
        }
        assert_eq!(session.revision(), before);
    }
}

fn mounted_box(registry: &Registry, quantity: u32) -> Session {
    let mut session = Session::new();
    let block = json!({"width":10,"height":10,"above":5,"below":5});
    for (id, params) in [
        ("doc.create_body", block.clone()),
        (
            "doc.occurrence",
            json!({"definition":"f1","x":40,"quantity":quantity}),
        ),
        (
            "doc.occurrence",
            json!({"definition":"f2","x":20,"spin":90,"quantity":quantity}),
        ),
        ("doc.create_body", block),
    ] {
        dispatch(registry, &mut session, id, params);
    }
    session
}

#[test]
fn nested_clash_and_lint_use_the_same_rotated_mount_and_occurrence_identity() {
    let registry = strict_registry();
    let mut session = mounted_box(&registry, 1);
    // Rotating the local 40 mm offset about Z puts the instance at (20, 40).
    for (y, overlap) in [(40, true), (0, false)] {
        dispatch(
            &registry,
            &mut session,
            "doc.place",
            json!({"id":"f4","x":20,"y":y,"z":0}),
        );
        let lint = dispatch(
            &registry,
            &mut session,
            "observe.lint",
            json!({"include_contacts":true}),
        );
        assert_eq!(lint["clean"], !overlap);
        for scope in [
            json!({}),
            json!({"a":"f3"}),
            json!({"a":"f2","b":"f4"}),
            json!({"a":"f1","b":"f4"}),
        ] {
            let report = dispatch(&registry, &mut session, "observe.clash", scope);
            let pairs = report["clashes"].as_array().unwrap();
            assert_eq!(pairs.len(), usize::from(overlap), "{report}");
            if overlap {
                assert_eq!(report["entities"], json!(["f3", "f4"]));
                assert!((pairs[0]["overlap_volume"].as_f64().unwrap() - 1000.).abs() < 1e-6);
            }
        }
    }
}

#[test]
fn an_unresolvable_mount_cannot_disappear_from_a_successful_check() {
    let registry = strict_registry();
    let mut session = mounted_box(&registry, 65536);
    let before = session.revision();
    for id in ["observe.lint", "observe.clash", "observe.facts"] {
        let error = registry
            .call(id, json!({}), &mut session, &UiSnapshot::default())
            .expect_err("quantity product exceeds the occurrence limit")
            .to_string();
        assert!(
            error.contains("f3") && error.contains("occurrence count"),
            "{error}"
        );
        assert_eq!(session.revision(), before);
    }
}

#[test]
fn sweep_checks_the_moving_part_against_the_mounted_box() {
    let registry = strict_registry();
    let mut session = mounted_box(&registry, 1);
    let frame = |id: &str| json!({"entity":id,"origin":[0.,0.,0.],"normal":[0.,0.,1.],"ref_axis":[1.,0.,0.]});
    for (id, params) in [
        ("doc.place", json!({"id":"f4","x":20,"y":40,"z":0})),
        (
            "doc.create_body",
            json!({"width":10,"height":10,"above":5,"below":5}),
        ),
        ("doc.place", json!({"id":"f5","x":20,"y":40,"z":-50})),
        (
            "doc.mate",
            json!({"id":"slide","parent":frame("f5"),"child":frame("f4"),"kind":{"kind":"concentric"}}),
        ),
    ] {
        dispatch(&registry, &mut session, id, params);
    }
    let result = dispatch(
        &registry,
        &mut session,
        "observe.kinematic_sweep",
        json!({"target":"f4","waypoints":[[20,40,12],[20,40,0]]}),
    );
    assert_eq!(result["has_clash"], true, "{result}");
    assert!(
        result["waypoints"][0]["colliding_pairs"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let hit = &result["waypoints"][1]["colliding_pairs"][0];
    assert_eq!((&hit["a"], &hit["b"]), (&json!("f3"), &json!("f4")));
    assert!((hit["overlap_volume"].as_f64().unwrap() - 1000.).abs() < 1e-6);
}

#[test]
fn a_checked_sweep_must_reach_each_requested_position() {
    let registry = strict_registry();
    let mut session = Session::new();
    for _ in 0..3 {
        dispatch(
            &registry,
            &mut session,
            "doc.create_body",
            json!({"width":10,"height":10,"above":2,"below":2}),
        );
    }
    dispatch(
        &registry,
        &mut session,
        "doc.place",
        json!({"id":"f3","x":0,"y":0,"z":30}),
    );
    let frame = |id: &str| json!({"entity":id,"origin":[0.,0.,0.],"normal":[0.,0.,1.],"ref_axis":[1.,0.,0.]});
    dispatch(
        &registry,
        &mut session,
        "doc.mate",
        json!({"id":"slide","parent":frame("f1"),"child":frame("f2"),"kind":{"kind":"concentric"}}),
    );
    let revision = session.revision();
    let sweep = dispatch(
        &registry,
        &mut session,
        "observe.kinematic_sweep",
        json!({"target":"f2","waypoints":[[0,0,30],[0,0,12.8]]}),
    );
    assert_eq!(sweep["has_clash"], true, "{sweep}");
    let far = &sweep["waypoints"][0];
    assert!((far["achieved"][2].as_f64().unwrap() - 30.).abs() < 1e-7);
    let pair = &far["colliding_pairs"][0];
    assert_eq!(pair["a"], "f2");
    assert_eq!(pair["b"], "f3");
    assert!((pair["overlap_volume"].as_f64().unwrap() - 400.).abs() < 1e-6);
    let near = &sweep["waypoints"][1];
    assert!((near["achieved"][2].as_f64().unwrap() - 12.8).abs() < 1e-7);
    assert!((near["min_clearance"].as_f64().unwrap() - 8.8).abs() < 1e-6);
    // X cannot change along the slider's Z axis, even if the mates still solve.
    let error = registry
        .call(
            "observe.kinematic_sweep",
            json!({"target":"f2","waypoints":[[0,0,6],[1,0,6]]}),
            &mut session,
            &UiSnapshot::default(),
        )
        .expect_err("off-axis waypoint cannot be certified")
        .to_string();
    assert!(
        error.contains("waypoint 2") && error.contains("f2"),
        "{error}"
    );
    assert_eq!(session.revision(), revision);
}
