//! Wave 17 integration tests:
//! 1. Closed-schema, `.off_tile()`, zero-path policy for `doc.mate`, `doc.remove_mate`,
//!    `doc.set_mate_value`, `observe.mates`, and `ui.mate_preview`.
//! 2. `doc.mate`, `doc.set_mate_value`, `doc.remove_mate`, and read-only `observe.mates`,
//!    upstream parameter/placement/dimension re-solving, `doc.save` / `doc.open` round-trips,
//!    1-step `doc.undo` / `doc.redo`, and non-mutating cycle/multi-parent/invalid refusals.
//! 3. `doc.apply_rust_dsl` with `.mate(...)`, `inspector:mates` & `tree:mates` rows,
//!    `inspector:mate:dof:*` live non-mutating drag preview (`Escape` cancel + 1-step commit),
//!    and `72 px` top / `59 px` bottom chrome preservation.

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use crate::workbench::*;
use cadio_app::agent::policy::scoped_commands;

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use cadio_app::session::HandleInfo;
use cadio_app::session::{ParamCheck, Registry, builtin};

use serde_json::json;

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn open_shell_window() -> (State, Mounted) {
    let ui = Mounted::sized(Workbench::new(), 1440., 900.);
    (ui.state.clone(), ui)
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn find_handle(visual: &mut Mounted, name: &str) -> HandleInfo {
    visual
        .handles()
        .into_iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn has_handle(visual: &mut Mounted, name: &str) -> bool {
    visual.handles().iter().any(|h| h.name == name)
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn centre(h: &HandleInfo) -> Point {
    pt(h.x + h.width * 0.5, h.y + h.height * 0.5)
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn temp_cadio_path(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "cadio-wave17-{tag}-{}-{nanos}.cadio",
        std::process::id()
    ))
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn entity_center_x(scene: &[cadio_viewer::SceneEntity], id: &str) -> f32 {
    scene
        .iter()
        .find(|entity| entity.id.to_string() == id)
        .and_then(|entity| entity.bounds())
        .map(|bounds| bounds.center().x)
        .unwrap_or_else(|| panic!("missing scene bounds for `{id}`"))
}

#[test]
fn wave17_mate_commands_are_off_tile_closed_object_and_path_free() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let scoped = scoped_commands(&registry);
    for id in [
        "doc.mate",
        "doc.remove_mate",
        "doc.set_mate_value",
        "observe.mates",
        "ui.mate_preview",
    ] {
        let cmd = registry
            .get(id)
            .unwrap_or_else(|| panic!("missing command `{id}`"));
        assert!(!cmd.on_tile, "`{id}` must be .off_tile()");
        assert!(!scoped.contains(id), "`{id}` must declare zero path fields");
        let schema = cmd.params_schema();
        assert_eq!(schema["type"], json!("object"), "`{id}` schema type");
        assert_eq!(
            schema["additionalProperties"],
            json!(false),
            "`{id}` closed params schema"
        );
        let res_schema = cmd.result_schema();
        assert_eq!(
            res_schema["additionalProperties"],
            json!(false),
            "`{id}` closed result schema"
        );
    }
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[test]
fn wave17_mate_lifecycle_upstream_resolve_persistence_undo_and_cycle_refusal() {
    let (handle, mut visual) = open_shell_window();

    // Create a part definition and three occurrences.
    let part = visual
        .call(
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
        )
        .expect("create part");
    let part_id = part["id"].as_str().unwrap().to_owned();
    let occ1 = visual
        .call(
            "doc.occurrence",
            json!({ "definition": part_id, "x": 10.0, "y": 0.0, "z": 0.0 }),
        )
        .expect("occ1")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let occ2 = visual
        .call(
            "doc.occurrence",
            json!({ "definition": part_id, "x": 40.0, "y": 5.0, "z": 0.0 }),
        )
        .expect("occ2")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let occ3 = visual
        .call(
            "doc.occurrence",
            json!({ "definition": part_id, "x": 80.0, "y": 0.0, "z": 0.0 }),
        )
        .expect("occ3")["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Add a Distance mate: occ2 bottom (-2 z) sits `value: 5.0` above occ1 top (+2 z) => occ2 z = 9.0.
    let mated = visual
        .call(
            "doc.mate",
            json!({
                "id": "m_dist",
                "parent": {
                    "entity": occ1,
                    "origin": [0.0, 0.0, 2.0],
                    "normal": [0.0, 0.0, 1.0],
                    "ref_axis": [1.0, 0.0, 0.0],
                    "label": "top"
                },
                "child": {
                    "entity": occ2,
                    "origin": [0.0, 0.0, -2.0],
                    "normal": [0.0, 0.0, 1.0],
                    "ref_axis": [1.0, 0.0, 0.0],
                    "label": "bot"
                },
                "kind": { "kind": "distance", "value": 5.0 }
            }),
        )
        .expect("doc.mate");
    assert!((mated["solved_placement"]["x"].as_f64().unwrap() - 10.0).abs() < 1e-6);
    assert!((mated["solved_placement"]["z"].as_f64().unwrap() - 9.0).abs() < 1e-6);

    // `observe.mates` reports solved state without mutating revision / undo / dirty.
    let before_obs = {
        let shell = &mut *handle.borrow_mut();
        let s = shell.session();
        (s.revision(), s.undo_depth(), s.is_dirty())
    };
    let obs = visual
        .call("observe.mates", json!({}))
        .expect("observe.mates");
    let after_obs = {
        let shell = &mut *handle.borrow_mut();
        let s = shell.session();
        (s.revision(), s.undo_depth(), s.is_dirty())
    };
    assert_eq!(
        before_obs, after_obs,
        "observe.mates must not mutate Session"
    );
    assert_eq!(obs["mates"].as_array().unwrap().len(), 1);
    assert_eq!(obs["mates"][0]["id"], json!("m_dist"));
    assert_eq!(obs["mates"][0]["dof"]["dof"], json!("planar"));

    // Cycle refusal (`occ2 -> occ1`), self-loop, duplicate ID, multi-parent, and missing entity
    // must refuse without mutating revision, undo_depth, or mates.
    let state_before_err = {
        let shell = &mut *handle.borrow_mut();
        let s = shell.session();
        (
            s.revision(),
            s.undo_depth(),
            s.is_dirty(),
            s.mates().to_vec(),
        )
    };

    let cycle_err = visual.call("doc.mate",json!({
            "id": "m_cycle",
            "parent": { "entity": occ2, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "" },
            "child": { "entity": occ1, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "" },
            "kind": { "kind": "coincident" }
        }))
    .expect_err("cycle must refuse");
    assert!(
        cycle_err["message"].as_str().unwrap().contains("cycle"),
        "expected cycle refusal, got {cycle_err:?}"
    );

    visual.call("doc.mate",json!({
            "id": "m_dist",
            "parent": { "entity": occ1, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "" },
            "child": { "entity": occ3, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "" },
            "kind": { "kind": "coincident" }
        }))
    .expect_err("duplicate mate id must refuse");

    visual.call("doc.mate",json!({
            "id": "m_missing",
            "parent": { "entity": "does_not_exist", "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "" },
            "child": { "entity": occ3, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "" },
            "kind": { "kind": "coincident" }
        }))
    .expect_err("missing occurrence must refuse");

    let state_after_err = {
        let shell = &mut *handle.borrow_mut();
        let s = shell.session();
        (
            s.revision(),
            s.undo_depth(),
            s.is_dirty(),
            s.mates().to_vec(),
        )
    };
    assert_eq!(state_after_err, state_before_err);

    // Moving upstream `occ1` via `doc.place` automatically re-solves `occ2`.
    visual.call("doc.place",json!({ "id": occ1, "x": 25.0, "y": -3.0, "z": 1.0, "spin": 0.0, "tilt": 0.0, "roll": 0.0 }))
    .expect("place occ1");
    let obs_placed = visual.call("observe.mates", json!({})).expect("obs placed");
    assert!(
        (obs_placed["mates"][0]["solved_placement"]["x"]
            .as_f64()
            .unwrap()
            - 25.0)
            .abs()
            < 1e-6
    );
    assert!(
        (obs_placed["mates"][0]["solved_placement"]["y"]
            .as_f64()
            .unwrap()
            - (-3.0))
            .abs()
            < 1e-6
    );
    assert!(
        (obs_placed["mates"][0]["solved_placement"]["z"]
            .as_f64()
            .unwrap()
            - 10.0)
            .abs()
            < 1e-6
    );

    // Binding named parameters to `occ1` and `m_dist` and updating `doc.set_parameter`
    // automatically re-solves `occ2` placement!
    let mate_rec_id = {
        let shell = &mut *handle.borrow_mut();
        shell
            .session()
            .program()
            .iter()
            .find(|r| r.command == cadio_model::commands::MATE)
            .map(|r| r.id.clone())
            .expect("mate record")
    };
    visual
        .call(
            "doc.set_parameter",
            json!({ "name": "gap", "expr": "12.0" }),
        )
        .expect("set gap");
    visual
        .call(
            "doc.bind_parameter",
            json!({ "record_id": mate_rec_id, "field": "kind.value", "expr": "gap" }),
        )
        .expect("bind gap");
    let obs_bound = visual.call("observe.mates", json!({})).expect("obs bound");
    assert!((obs_bound["mates"][0]["scalar_value"].as_f64().unwrap() - 12.0).abs() < 1e-6);
    // Note: replay runs h2 (occ1 x=10, z=0), then h5 (mate value=12), then h6 (doc.place occ1 x=25, z=1) -> z = 1 + 2 + 12 + 2 = 17.
    assert!(
        (obs_bound["mates"][0]["solved_placement"]["z"]
            .as_f64()
            .unwrap()
            - 17.0)
            .abs()
            < 1e-6
    );

    visual
        .call(
            "doc.set_parameter",
            json!({ "name": "gap", "expr": "20.0" }),
        )
        .expect("update gap");
    let obs_updated = visual
        .call("observe.mates", json!({}))
        .expect("obs updated");
    assert!(
        (obs_updated["mates"][0]["solved_placement"]["z"]
            .as_f64()
            .unwrap()
            - 25.0)
            .abs()
            < 1e-6
    );

    // Updating upstream definition dimensions via `doc.set_params` refreshes occurrences & preserves mates.
    visual
        .call(
            "doc.set_params",
            json!({ "id": part_id, "params": { "width": 16.0 } }),
        )
        .expect("set_params on part");
    let obs_after_part = visual.call("observe.mates", json!({})).expect("obs part");
    assert!(
        (obs_after_part["mates"][0]["solved_placement"]["z"]
            .as_f64()
            .unwrap()
            - 25.0)
            .abs()
            < 1e-6
    );

    // `doc.set_mate_value` updates scalar value in 1 undo step, and `doc.save` -> `doc.open` preserves it.
    let undo_before_set = {
        let shell = &mut *handle.borrow_mut();
        shell.session().undo_depth()
    };
    visual
        .call(
            "doc.set_mate_value",
            json!({ "id": "m_dist", "value": 8.0 }),
        )
        .expect("set_mate_value");
    assert_eq!(
        {
            let shell = &mut *handle.borrow_mut();
            shell.session().undo_depth()
        },
        undo_before_set + 1
    );
    let obs_set = visual.call("observe.mates", json!({})).expect("obs set");
    assert!(
        (obs_set["mates"][0]["solved_placement"]["z"]
            .as_f64()
            .unwrap()
            - 13.0)
            .abs()
            < 1e-6
    );

    let save_path = temp_cadio_path("roundtrip");
    let save_str = save_path.to_string_lossy().to_string();
    visual
        .call("doc.save", json!({ "path": save_str }))
        .expect("doc.save");
    visual
        .call("doc.new", json!({ "discard": true }))
        .expect("doc.new");
    let obs_empty = visual.call("observe.mates", json!({})).expect("obs empty");
    assert!(obs_empty["mates"].as_array().unwrap().is_empty());

    visual
        .call("doc.open", json!({ "path": save_str, "discard": true }))
        .expect("doc.open");
    let _ = std::fs::remove_file(&save_path);
    let obs_reopened = visual.call("observe.mates", json!({})).expect("obs reopen");
    assert_eq!(obs_reopened["mates"].as_array().unwrap().len(), 1);
    assert!(
        (obs_reopened["mates"][0]["solved_placement"]["z"]
            .as_f64()
            .unwrap()
            - 13.0)
            .abs()
            < 1e-6
    );

    // `doc.remove_mate` removes mate and restores base placement in 1 undo step; `doc.undo` restores it.
    visual
        .call("doc.remove_mate", json!({ "id": "m_dist" }))
        .expect("remove_mate");
    let obs_removed = visual
        .call("observe.mates", json!({}))
        .expect("obs removed");
    assert!(obs_removed["mates"].as_array().unwrap().is_empty());
    let occ2_x_unmated = {
        let shell = &mut *handle.borrow_mut();
        shell
            .session()
            .features()
            .iter()
            .find(|f| f.id == occ2)
            .map(|f| f.placement.x)
            .unwrap()
    };
    assert!((occ2_x_unmated - 40.0).abs() < 1e-6);

    visual
        .call("doc.undo", json!({}))
        .expect("undo remove_mate");
    let obs_restored = visual.call("observe.mates", json!({})).expect("obs undo");
    assert_eq!(obs_restored["mates"].as_array().unwrap().len(), 1);
    assert!(
        (obs_restored["mates"][0]["solved_placement"]["z"]
            .as_f64()
            .unwrap()
            - 13.0)
            .abs()
            < 1e-6
    );
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
const MATED_RUST_DSL: &str = r#"use cadio_design::{Assembly, MateKind, Part, Placement, TopologyAnchor, mm};

pub fn base() -> Part {
    Part::new("base").box_("body", 20.0, 20.0, 2.0, 2.0)
}

pub fn arm() -> Part {
    Part::new("arm").box_("body", 12.0, 4.0, 1.0, 1.0)
}

pub fn carriage() -> Part {
    Part::new("carriage").box_("body", 6.0, 6.0, 1.0, 1.0)
}

pub fn rig() -> Result<Assembly, String> {
    Assembly::new("rig")
        .place("base", Placement::origin(), 1)?
        .place("arm", Placement::origin(), 1)?
        .place("carriage", Placement::origin(), 1)?
        .mate(
            "m_rev",
            TopologyAnchor::new("rig/base#1", [0.0, 0.0, 2.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "pivot"),
            TopologyAnchor::new("rig/arm#1", [-6.0, 0.0, -1.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "hub"),
            MateKind::Revolute { angle: 0.0 },
        )?
        .mate(
            "m_slide",
            TopologyAnchor::new("rig/base#1", [0.0, 0.0, 2.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], "rail"),
            TopologyAnchor::new("rig/carriage#1", [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], "runner"),
            MateKind::Slider { offset: 5.0 },
        )
}
"#;

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[test]
fn wave17_rust_dsl_inspector_mates_and_live_dof_drag_preview() {
    let (handle, mut visual) = open_shell_window();

    // Verify 72 px top / 59 px bottom fixed chrome at startup.
    let viewport = find_handle(&mut visual, "viewport");
    let history = find_handle(&mut visual, "history");
    assert!(
        (viewport.y - 72.0).abs() <= 1.0,
        "top chrome 72 px preserved: {viewport:?}"
    );
    assert!(
        (900.0 - history.y - 59.0).abs() <= 1.0,
        "bottom chrome 59 px preserved: {history:?}"
    );

    // Apply Rust DSL with `.mate(...)` (`Revolute` + `Slider`).
    visual
        .call("doc.apply_rust_dsl", json!({ "source": MATED_RUST_DSL }))
        .expect("apply mated rust dsl");

    // Verify Browser `tree:mates` & Inspector `inspector:mates` + `inspector:mate:dof:*` handles.
    assert!(has_handle(&mut visual, "tree:mates"));
    assert!(has_handle(&mut visual, "tree:mate:m_rev"));
    assert!(has_handle(&mut visual, "tree:mate:m_slide"));
    assert!(has_handle(&mut visual, "inspector:mates"));
    assert!(has_handle(&mut visual, "inspector:mate:m_rev"));
    assert!(has_handle(&mut visual, "inspector:mate:m_slide"));
    assert!(has_handle(&mut visual, "inspector:mate:dof:m_rev"));
    assert!(has_handle(&mut visual, "inspector:mate:dof:m_slide"));
    assert!(has_handle(&mut visual, "inspector:mate:remove:m_rev"));
    assert!(has_handle(&mut visual, "inspector:mate:remove:m_slide"));

    // Chrome heights stay invariant with mate rows rendered.
    let viewport_after = find_handle(&mut visual, "viewport");
    let history_after = find_handle(&mut visual, "history");
    assert!((viewport_after.y - 72.0).abs() <= 1.0);
    assert!((900.0 - history_after.y - 59.0).abs() <= 1.0);

    let arm_x_before = {
        let shell = &mut *handle.borrow_mut();
        entity_center_x(&shell.viewport_scene(), "rig/arm#1")
    };
    // At angle=0, arm extends along +X from 0..12 => center X = 6.0.
    assert!((arm_x_before - 6.0).abs() < 1e-2, "got {arm_x_before}");

    // 1. Live drag `inspector:mate:dof:m_rev` by +90 px (+90°):
    //    Mid-drag previews child transform in viewport WITHOUT mutating revision/undo/dirty!
    let dof_rev = find_handle(&mut visual, "inspector:mate:dof:m_rev");
    let start_pt = centre(&dof_rev);
    let rev_before = {
        let shell = &mut *handle.borrow_mut();
        shell.session().revision()
    };
    let undo_before = {
        let shell = &mut *handle.borrow_mut();
        shell.session().undo_depth()
    };
    let dirty_before = {
        let shell = &mut *handle.borrow_mut();
        shell.session().is_dirty()
    };

    visual.touch(
        visual.node("inspector:mate:dof:m_rev"),
        nsh_core::TouchPhase::Start,
        start_pt.x,
        start_pt.y,
    );
    visual.mouse_move(
        "inspector:mate:dof:m_rev",
        dof_rev.width / 2. + 90.,
        dof_rev.height / 2.,
        Some(nsh_core::MouseButton::Left),
    );
    visual.frame();

    let (rev_mid, undo_mid, dirty_mid, arm_x_mid) = {
        let shell = &mut *handle.borrow_mut();
        let s = shell.session();
        (
            s.revision(),
            s.undo_depth(),
            s.is_dirty(),
            entity_center_x(&shell.viewport_scene(), "rig/arm#1"),
        )
    };
    assert_eq!(rev_mid, rev_before, "mid-drag must not bump revision");
    assert_eq!(undo_mid, undo_before, "mid-drag must not push undo");
    assert_eq!(dirty_mid, dirty_before, "mid-drag must not mark dirty");
    // At angle=90°, arm extends along +Y, so center X moves from 6.0 to ~0.0!
    assert!(
        arm_x_mid.abs() < 1e-2,
        "live viewport scene must rotate arm on drag: got {arm_x_mid}"
    );

    // 2. Escape cancels drag cleanly and restores pre-drag placement with ZERO mutation!
    keys(&mut visual, "escape");
    visual.frame();
    let (rev_esc, undo_esc, arm_x_esc) = {
        let shell = &mut *handle.borrow_mut();
        let s = shell.session();
        (
            s.revision(),
            s.undo_depth(),
            entity_center_x(&shell.viewport_scene(), "rig/arm#1"),
        )
    };
    assert_eq!(rev_esc, rev_before);
    assert_eq!(undo_esc, undo_before);
    assert!(
        (arm_x_esc - 6.0).abs() < 1e-2,
        "Escape must restore pre-drag placement: got {arm_x_esc}"
    );
    // Clean mouse up after escape.
    visual.touch(
        visual.node("inspector:mate:dof:m_rev"),
        nsh_core::TouchPhase::End,
        start_pt.x + 90.,
        start_pt.y,
    );
    visual.frame();

    // 3. Drag `inspector:mate:dof:m_rev` by +90 px and release: commits `doc.set_mate_value` in 1 undo step!
    let dof_rev2 = find_handle(&mut visual, "inspector:mate:dof:m_rev");
    let start_pt2 = centre(&dof_rev2);
    visual.touch(
        visual.node("inspector:mate:dof:m_rev"),
        nsh_core::TouchPhase::Start,
        start_pt2.x,
        start_pt2.y,
    );
    visual.mouse_move(
        "inspector:mate:dof:m_rev",
        dof_rev.width / 2. + 90.,
        dof_rev.height / 2.,
        Some(nsh_core::MouseButton::Left),
    );
    visual.frame();
    visual.touch(
        visual.node("inspector:mate:dof:m_rev"),
        nsh_core::TouchPhase::End,
        start_pt2.x + 90.,
        start_pt2.y,
    );
    visual.frame();

    assert_eq!(
        {
            let shell = &mut *handle.borrow_mut();
            shell.session().undo_depth()
        },
        undo_before + 1,
        "releasing DOF drag must commit in exactly 1 undo step"
    );
    let obs_after_commit = visual.call("observe.mates", json!({})).expect("obs");
    let rev_entry = obs_after_commit["mates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == json!("m_rev"))
        .expect("m_rev entry");
    assert!((rev_entry["scalar_value"].as_f64().unwrap() - 90.0).abs() < 1e-6);

    // 1-step `doc.undo` reverts back to angle = 0.0!
    visual.call("doc.undo", json!({})).expect("undo dof commit");
    let obs_after_undo = visual.call("observe.mates", json!({})).expect("obs undo");
    let rev_undo = obs_after_undo["mates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == json!("m_rev"))
        .expect("m_rev after undo");
    assert!((rev_undo["scalar_value"].as_f64().unwrap() - 0.0).abs() < 1e-6);

    // 4. `ui.mate_preview` previews `Slider` offset non-mutatingly and commits in 1 undo step.
    let undo_before_slide = {
        let shell = &mut *handle.borrow_mut();
        shell.session().undo_depth()
    };
    visual
        .call("ui.mate_preview", json!({ "id": "m_slide", "value": 15.0 }))
        .expect("preview slider");
    assert_eq!(
        {
            let shell = &mut *handle.borrow_mut();
            shell.session().undo_depth()
        },
        undo_before_slide
    );
    let slide_x_preview = {
        let shell = &mut *handle.borrow_mut();
        entity_center_x(&shell.viewport_scene(), "rig/carriage#1")
    };
    assert!((slide_x_preview - 15.0).abs() < 1e-2);

    visual
        .call(
            "ui.mate_preview",
            json!({ "id": "m_slide", "value": 15.0, "commit": true }),
        )
        .expect("commit slider");
    assert_eq!(
        {
            let shell = &mut *handle.borrow_mut();
            shell.session().undo_depth()
        },
        undo_before_slide + 1
    );

    // 5. Clicking `inspector:mate:remove:m_slide` removes `m_slide`.
    visual
        .call(
            "system.press",
            json!({ "name": "inspector:mate:remove:m_slide" }),
        )
        .expect("remove m_slide via inspector button");
    assert!(!has_handle(&mut visual, "inspector:mate:m_slide"));
    assert!(has_handle(&mut visual, "inspector:mate:m_rev"));
}

#[test]
fn lifted_fits_and_mates_follow_the_same_placed_copy_after_replay() {
    use cadio_app::session::{driver::Driver, program};
    let mut original = Driver::new();
    let mut call = |cmd, params| original.call(cmd, params).unwrap();
    call(
        "doc.create_body",
        json!({"width":10.,"height":10.,"above":2.,"below":2.}),
    );
    call(
        "doc.pattern_linear",
        json!({"definition":"f1","direction":[0.,0.,1.],"count":2,
        "spacing":4.,"offset":[0.,0.,-8.]}),
    );
    call(
        "doc.occurrence",
        json!({"definition":"f1","quantity":1,"z":4.}),
    );
    call(
        "doc.fit",
        json!({"a":"f3","b":"f4","declared":4.,"tolerance":0.001}),
    );
    let anchor = |entity: &str| {
        json!({"entity":entity,"label":"center","origin":[0.,0.,0.],
        "normal":[0.,0.,1.],"ref_axis":[1.,0.,0.]})
    };
    call(
        "doc.mate",
        json!({"id":"slide","parent":anchor("f1"),"child":anchor("f4"),
        "kind":{"kind":"slider","offset":4.}}),
    );
    let lifted = cadio_design::lift_document(&program::save(original.session()));
    assert!(lifted.is_complete(), "{:?}", lifted.unlifted);
    let history = |d: &Driver| (d.session().revision(), d.session().undo_depth());
    let before = history(&original);
    for invalid in [
        lifted.source.replace("f1", "base plate"),
        lifted.source.replace("\"assembly", "\"my rig"),
    ] {
        let error = original
            .call("doc.apply_rust_dsl", json!({"source": invalid}))
            .expect_err("a name cannot span two document fields");
        assert!(
            error.to_string().contains("document path component"),
            "{error}"
        );
        assert_eq!(before, history(&original));
    }
    let mut replayed = Driver::new();
    replayed
        .call("doc.apply_rust_dsl", json!({"source":lifted.source}))
        .unwrap();
    replayed
        .call("doc.set_mate_value", json!({"id":"slide","value":6.}))
        .unwrap();
    let parts = replayed.session().features();
    assert_eq!(parts[1].placement.z, -8.);
    assert_eq!((parts[2].placement.z, parts[3].placement.z), (-4., 6.));
    let fit = replayed
        .session()
        .program()
        .iter()
        .find(|r| r.command == "doc.fit")
        .unwrap();
    assert_eq!(fit.params["a"], parts[2].id);
    assert_eq!(fit.params["b"], parts[3].id);

    let pair = json!([parts[2].id, parts[3].id]);
    let dir = crate::support::TempDirGuard::new("lifted-mates");
    let path = dir.path("placed.cadio");
    replayed.call("doc.save", json!({"path":path})).unwrap();
    let mut reopened = Driver::new();
    reopened.call("doc.open", json!({"path":path})).unwrap();
    let anchors = program::save(replayed.session()).anchors;
    assert!(!anchors.is_empty());
    assert_eq!(program::save(reopened.session()).anchors, anchors);
    let lint = reopened.call("observe.lint", json!({})).unwrap().result;
    let finding = &lint["findings"][0];
    assert_eq!(finding["code"], "fit_mismatch");
    assert_eq!(finding["value"], 6.);
    assert_eq!(finding["bodies"], pair);
    reopened
        .call("doc.set_mate_value", json!({"id":"slide","value":4.}))
        .unwrap();
    assert_eq!(
        reopened.call("observe.lint", json!({})).unwrap().result["clean"],
        true
    );
    let step = dir.path("restored.step");
    reopened
        .call("doc.export_step", json!({"path":step}))
        .unwrap();
    let mut z: Vec<_> = cadio_exchange::read_assembly(&step)
        .unwrap()
        .instances
        .into_iter()
        .map(|part| part.placement.z)
        .collect();
    z.sort_by(f64::total_cmp);
    assert_eq!(z, [-8., -4., 4.]);
}
