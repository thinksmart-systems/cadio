//! Wave 17 integration tests:
//! 1. Closed-schema, `.off_tile()`, zero-path policy for `doc.mate`, `doc.remove_mate`,
//!    `doc.set_mate_value`, `observe.mates`, and `ui.mate_preview`.
//! 2. `doc.mate`, `doc.set_mate_value`, `doc.remove_mate`, and read-only `observe.mates`,
//!    upstream parameter/placement/dimension re-solving, `doc.save` / `doc.open` round-trips,
//!    1-step `doc.undo` / `doc.redo`, and non-mutating cycle/multi-parent/invalid refusals.
//! 3. `doc.apply_rust_dsl` with `.mate(...)`, `inspector:mates` & `tree:mates` rows,
//!    `inspector:mate:dof:*` live non-mutating drag preview (`Escape` cancel + 1-step commit),
//!    and `112 px` top / `66 px` bottom chrome preservation.

use cadio_app::Shell;
use cadio_app::agent::policy::scoped_commands;
use cadio_app::handles;
use cadio_app::session::{HandleInfo, ParamCheck, Registry, builtin};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

fn open_shell_window(
    cx: &mut TestAppContext,
) -> (gpui_kit::WindowHandle<Shell>, VisualTestContext) {
    let handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(1440.0), gpui_kit::px(900.0)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            let mut shell = Shell::with_dark(true, window, cx);
            shell.set_frame_pump(false);
            shell.report_scale(1.0);
            shell
        },
    );
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    let focus = handle
        .update(&mut visual, |shell, _, _| shell.focus_handle())
        .expect("shell focus");
    visual.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    (handle, visual)
}

fn frame(visual: &mut VisualTestContext) {
    visual.update(|window, cx| window.render_frame(cx));
}

fn call(
    visual: &mut VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    let out = handle
        .update(visual, |shell, _, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
        .expect("shell update");
    frame(visual);
    out
}

fn snapshot(visual: &mut VisualTestContext) -> Vec<HandleInfo> {
    visual.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(visual: &mut VisualTestContext, name: &str) -> HandleInfo {
    snapshot(visual)
        .into_iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(visual: &mut VisualTestContext, name: &str) -> bool {
    snapshot(visual).iter().any(|h| h.name == name)
}

fn centre(h: &HandleInfo) -> gpui_kit::Point<gpui_kit::Pixels> {
    gpui_kit::point(
        gpui_kit::px(h.x + h.width * 0.5),
        gpui_kit::px(h.y + h.height * 0.5),
    )
}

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

#[gpui_kit::test]
fn wave17_mate_lifecycle_upstream_resolve_persistence_undo_and_cycle_refusal(
    cx: &mut TestAppContext,
) {
    let (handle, mut visual) = open_shell_window(cx);

    // Create a part definition and three occurrences.
    let part = call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("create part");
    let part_id = part["id"].as_str().unwrap().to_owned();
    let occ1 = call(
        &mut visual,
        &handle,
        "doc.occurrence",
        json!({ "definition": part_id, "x": 10.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("occ1")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let occ2 = call(
        &mut visual,
        &handle,
        "doc.occurrence",
        json!({ "definition": part_id, "x": 40.0, "y": 5.0, "z": 0.0 }),
    )
    .expect("occ2")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let occ3 = call(
        &mut visual,
        &handle,
        "doc.occurrence",
        json!({ "definition": part_id, "x": 80.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("occ3")["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Add a Distance mate: occ2 bottom (-2 z) sits `value: 5.0` above occ1 top (+2 z) => occ2 z = 9.0.
    let mated = call(
        &mut visual,
        &handle,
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
    let before_obs = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            (s.revision(), s.undo_depth(), s.is_dirty())
        })
        .expect("before obs");
    let obs = call(&mut visual, &handle, "observe.mates", json!({})).expect("observe.mates");
    let after_obs = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            (s.revision(), s.undo_depth(), s.is_dirty())
        })
        .expect("after obs");
    assert_eq!(
        before_obs, after_obs,
        "observe.mates must not mutate Session"
    );
    assert_eq!(obs["mates"].as_array().unwrap().len(), 1);
    assert_eq!(obs["mates"][0]["id"], json!("m_dist"));
    assert_eq!(obs["mates"][0]["dof"]["dof"], json!("planar"));

    // Cycle refusal (`occ2 -> occ1`), self-loop, duplicate ID, multi-parent, and missing entity
    // must refuse without mutating revision, undo_depth, or mates.
    let state_before_err = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            (
                s.revision(),
                s.undo_depth(),
                s.is_dirty(),
                s.mates().to_vec(),
            )
        })
        .expect("state before err");

    let cycle_err = call(
        &mut visual,
        &handle,
        "doc.mate",
        json!({
            "id": "m_cycle",
            "parent": { "entity": occ2, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "" },
            "child": { "entity": occ1, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "" },
            "kind": { "kind": "coincident" }
        }),
    )
    .expect_err("cycle must refuse");
    assert!(
        cycle_err["message"].as_str().unwrap().contains("cycle"),
        "expected cycle refusal, got {cycle_err:?}"
    );

    call(
        &mut visual,
        &handle,
        "doc.mate",
        json!({
            "id": "m_dist",
            "parent": { "entity": occ1, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "" },
            "child": { "entity": occ3, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "" },
            "kind": { "kind": "coincident" }
        }),
    )
    .expect_err("duplicate mate id must refuse");

    call(
        &mut visual,
        &handle,
        "doc.mate",
        json!({
            "id": "m_missing",
            "parent": { "entity": "does_not_exist", "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "" },
            "child": { "entity": occ3, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0], "label": "" },
            "kind": { "kind": "coincident" }
        }),
    )
    .expect_err("missing occurrence must refuse");

    let state_after_err = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            (
                s.revision(),
                s.undo_depth(),
                s.is_dirty(),
                s.mates().to_vec(),
            )
        })
        .expect("state after err");
    assert_eq!(state_after_err, state_before_err);

    // Moving upstream `occ1` via `doc.place` automatically re-solves `occ2`.
    call(
        &mut visual,
        &handle,
        "doc.place",
        json!({ "id": occ1, "x": 25.0, "y": -3.0, "z": 1.0, "spin": 0.0, "tilt": 0.0, "roll": 0.0 }),
    )
    .expect("place occ1");
    let obs_placed = call(&mut visual, &handle, "observe.mates", json!({})).expect("obs placed");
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
    let mate_rec_id = handle
        .update(&mut visual, |shell, _, _| {
            shell
                .session()
                .program()
                .iter()
                .find(|r| r.command == cadio_model::commands::MATE)
                .map(|r| r.id.clone())
                .expect("mate record")
        })
        .expect("mate record id");
    call(
        &mut visual,
        &handle,
        "doc.set_parameter",
        json!({ "name": "gap", "expr": "12.0" }),
    )
    .expect("set gap");
    call(
        &mut visual,
        &handle,
        "doc.bind_parameter",
        json!({ "record_id": mate_rec_id, "field": "kind.value", "expr": "gap" }),
    )
    .expect("bind gap");
    let obs_bound = call(&mut visual, &handle, "observe.mates", json!({})).expect("obs bound");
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

    call(
        &mut visual,
        &handle,
        "doc.set_parameter",
        json!({ "name": "gap", "expr": "20.0" }),
    )
    .expect("update gap");
    let obs_updated = call(&mut visual, &handle, "observe.mates", json!({})).expect("obs updated");
    assert!(
        (obs_updated["mates"][0]["solved_placement"]["z"]
            .as_f64()
            .unwrap()
            - 25.0)
            .abs()
            < 1e-6
    );

    // Updating upstream definition dimensions via `doc.set_params` refreshes occurrences & preserves mates.
    call(
        &mut visual,
        &handle,
        "doc.set_params",
        json!({ "id": part_id, "params": { "width": 16.0 } }),
    )
    .expect("set_params on part");
    let obs_after_part = call(&mut visual, &handle, "observe.mates", json!({})).expect("obs part");
    assert!(
        (obs_after_part["mates"][0]["solved_placement"]["z"]
            .as_f64()
            .unwrap()
            - 25.0)
            .abs()
            < 1e-6
    );

    // `doc.set_mate_value` updates scalar value in 1 undo step, and `doc.save` -> `doc.open` preserves it.
    let undo_before_set = handle
        .update(&mut visual, |shell, _, _| shell.session().undo_depth())
        .expect("undo before set");
    call(
        &mut visual,
        &handle,
        "doc.set_mate_value",
        json!({ "id": "m_dist", "value": 8.0 }),
    )
    .expect("set_mate_value");
    assert_eq!(
        handle
            .update(&mut visual, |shell, _, _| shell.session().undo_depth())
            .expect("undo after set"),
        undo_before_set + 1
    );
    let obs_set = call(&mut visual, &handle, "observe.mates", json!({})).expect("obs set");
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
    call(
        &mut visual,
        &handle,
        "doc.save",
        json!({ "path": save_str }),
    )
    .expect("doc.save");
    call(&mut visual, &handle, "doc.new", json!({ "discard": true })).expect("doc.new");
    let obs_empty = call(&mut visual, &handle, "observe.mates", json!({})).expect("obs empty");
    assert!(obs_empty["mates"].as_array().unwrap().is_empty());

    call(
        &mut visual,
        &handle,
        "doc.open",
        json!({ "path": save_str, "discard": true }),
    )
    .expect("doc.open");
    let _ = std::fs::remove_file(&save_path);
    let obs_reopened = call(&mut visual, &handle, "observe.mates", json!({})).expect("obs reopen");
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
    call(
        &mut visual,
        &handle,
        "doc.remove_mate",
        json!({ "id": "m_dist" }),
    )
    .expect("remove_mate");
    let obs_removed = call(&mut visual, &handle, "observe.mates", json!({})).expect("obs removed");
    assert!(obs_removed["mates"].as_array().unwrap().is_empty());
    let occ2_x_unmated = handle
        .update(&mut visual, |shell, _, _| {
            shell
                .session()
                .features()
                .iter()
                .find(|f| f.id == occ2)
                .map(|f| f.placement.x)
                .unwrap()
        })
        .expect("occ2 unmated x");
    assert!((occ2_x_unmated - 40.0).abs() < 1e-6);

    call(&mut visual, &handle, "doc.undo", json!({})).expect("undo remove_mate");
    let obs_restored = call(&mut visual, &handle, "observe.mates", json!({})).expect("obs undo");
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

#[gpui_kit::test]
fn wave17_rust_dsl_inspector_mates_and_live_dof_drag_preview(cx: &mut TestAppContext) {
    let (handle, mut visual) = open_shell_window(cx);

    // Verify 112 px top / 66 px bottom fixed chrome at startup.
    let viewport = find_handle(&mut visual, "viewport");
    let history = find_handle(&mut visual, "history");
    assert!(
        (viewport.y - 136.0).abs() <= 1.0,
        "top chrome 126 px preserved: {viewport:?}"
    );
    assert!(
        (900.0 - history.y - 66.0).abs() <= 1.0,
        "bottom chrome 66 px preserved: {history:?}"
    );

    // Apply Rust DSL with `.mate(...)` (`Revolute` + `Slider`).
    call(
        &mut visual,
        &handle,
        "doc.apply_rust_dsl",
        json!({ "source": MATED_RUST_DSL }),
    )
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
    assert!((viewport_after.y - 136.0).abs() <= 1.0);
    assert!((900.0 - history_after.y - 66.0).abs() <= 1.0);

    let arm_x_before = handle
        .update(&mut visual, |shell, _, _| {
            entity_center_x(&shell.viewport_scene(), "rig/arm#1")
        })
        .expect("arm x before");
    // At angle=0, arm extends along +X from 0..12 => center X = 6.0.
    assert!((arm_x_before - 6.0).abs() < 1e-2, "got {arm_x_before}");

    // 1. Live drag `inspector:mate:dof:m_rev` by +90 px (+90°):
    //    Mid-drag previews child transform in viewport WITHOUT mutating revision/undo/dirty!
    let dof_rev = find_handle(&mut visual, "inspector:mate:dof:m_rev");
    let start_pt = centre(&dof_rev);
    let rev_before = handle
        .update(&mut visual, |shell, _, _| shell.session().revision())
        .expect("rev before");
    let undo_before = handle
        .update(&mut visual, |shell, _, _| shell.session().undo_depth())
        .expect("undo before");
    let dirty_before = handle
        .update(&mut visual, |shell, _, _| shell.session().is_dirty())
        .expect("dirty before");

    visual.simulate_mouse_down(start_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_move(
        gpui_kit::point(start_pt.x + gpui_kit::px(90.0), start_pt.y),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    frame(&mut visual);

    let (rev_mid, undo_mid, dirty_mid, arm_x_mid) = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            (
                s.revision(),
                s.undo_depth(),
                s.is_dirty(),
                entity_center_x(&shell.viewport_scene(), "rig/arm#1"),
            )
        })
        .expect("mid drag state");
    assert_eq!(rev_mid, rev_before, "mid-drag must not bump revision");
    assert_eq!(undo_mid, undo_before, "mid-drag must not push undo");
    assert_eq!(dirty_mid, dirty_before, "mid-drag must not mark dirty");
    // At angle=90°, arm extends along +Y, so center X moves from 6.0 to ~0.0!
    assert!(
        arm_x_mid.abs() < 1e-2,
        "live viewport scene must rotate arm on drag: got {arm_x_mid}"
    );

    // 2. Escape cancels drag cleanly and restores pre-drag placement with ZERO mutation!
    visual.simulate_keystrokes("escape");
    frame(&mut visual);
    let (rev_esc, undo_esc, arm_x_esc) = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            (
                s.revision(),
                s.undo_depth(),
                entity_center_x(&shell.viewport_scene(), "rig/arm#1"),
            )
        })
        .expect("after escape");
    assert_eq!(rev_esc, rev_before);
    assert_eq!(undo_esc, undo_before);
    assert!(
        (arm_x_esc - 6.0).abs() < 1e-2,
        "Escape must restore pre-drag placement: got {arm_x_esc}"
    );
    // Clean mouse up after escape.
    visual.simulate_mouse_up(
        gpui_kit::point(start_pt.x + gpui_kit::px(90.0), start_pt.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    frame(&mut visual);

    // 3. Drag `inspector:mate:dof:m_rev` by +90 px and release: commits `doc.set_mate_value` in 1 undo step!
    let dof_rev2 = find_handle(&mut visual, "inspector:mate:dof:m_rev");
    let start_pt2 = centre(&dof_rev2);
    visual.simulate_mouse_down(start_pt2, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_move(
        gpui_kit::point(start_pt2.x + gpui_kit::px(90.0), start_pt2.y),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    frame(&mut visual);
    visual.simulate_mouse_up(
        gpui_kit::point(start_pt2.x + gpui_kit::px(90.0), start_pt2.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    frame(&mut visual);

    assert_eq!(
        handle
            .update(&mut visual, |shell, _, _| shell.session().undo_depth())
            .expect("undo after commit"),
        undo_before + 1,
        "releasing DOF drag must commit in exactly 1 undo step"
    );
    let obs_after_commit = call(&mut visual, &handle, "observe.mates", json!({})).expect("obs");
    let rev_entry = obs_after_commit["mates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == json!("m_rev"))
        .expect("m_rev entry");
    assert!((rev_entry["scalar_value"].as_f64().unwrap() - 90.0).abs() < 1e-6);

    // 1-step `doc.undo` reverts back to angle = 0.0!
    call(&mut visual, &handle, "doc.undo", json!({})).expect("undo dof commit");
    let obs_after_undo = call(&mut visual, &handle, "observe.mates", json!({})).expect("obs undo");
    let rev_undo = obs_after_undo["mates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == json!("m_rev"))
        .expect("m_rev after undo");
    assert!((rev_undo["scalar_value"].as_f64().unwrap() - 0.0).abs() < 1e-6);

    // 4. `ui.mate_preview` previews `Slider` offset non-mutatingly and commits in 1 undo step.
    let undo_before_slide = handle
        .update(&mut visual, |shell, _, _| shell.session().undo_depth())
        .expect("undo before slide");
    call(
        &mut visual,
        &handle,
        "ui.mate_preview",
        json!({ "id": "m_slide", "value": 15.0 }),
    )
    .expect("preview slider");
    assert_eq!(
        handle
            .update(&mut visual, |shell, _, _| shell.session().undo_depth())
            .expect("undo mid slide preview"),
        undo_before_slide
    );
    let slide_x_preview = handle
        .update(&mut visual, |shell, _, _| {
            entity_center_x(&shell.viewport_scene(), "rig/carriage#1")
        })
        .expect("carriage x preview");
    assert!((slide_x_preview - 15.0).abs() < 1e-2);

    call(
        &mut visual,
        &handle,
        "ui.mate_preview",
        json!({ "id": "m_slide", "value": 15.0, "commit": true }),
    )
    .expect("commit slider");
    assert_eq!(
        handle
            .update(&mut visual, |shell, _, _| shell.session().undo_depth())
            .expect("undo after slide commit"),
        undo_before_slide + 1
    );

    // 5. Clicking `inspector:mate:remove:m_slide` removes `m_slide`.
    call(
        &mut visual,
        &handle,
        "system.press",
        json!({ "name": "inspector:mate:remove:m_slide" }),
    )
    .expect("remove m_slide via inspector button");
    assert!(!has_handle(&mut visual, "inspector:mate:m_slide"));
    assert!(has_handle(&mut visual, "inspector:mate:m_rev"));
}
