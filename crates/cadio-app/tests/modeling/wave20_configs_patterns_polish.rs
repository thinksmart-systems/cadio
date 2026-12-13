//! Wave 20 Stage 20C integration tests:
//! 1. `doc.mirror` (exact B-Rep reflection, closed volume parity, upstream param rebuild,
//!    1-step undo/redo, invalid plane/missing source/unknown-field refusals).
//! 2. `doc.pattern_linear` and `doc.pattern_circular` (deterministic occurrence expansion,
//!    BOM counts with zero duplicate solid geometry, 1-step undo/redo, validation).
//! 3. `doc.set_configuration`, `doc.activate_configuration`, `doc.remove_configuration`,
//!    `observe.configurations`, `.cadio` `! config` / `! active_config` persistence, and
//!    `CONFIGURATIONS` pill switcher (`inspector:config:{name}`) above `PARAMETERS`.
//! 4. Collapsible `PROVENANCE` (`provenance_collapsed: true` default, `ui.provenance_toggle`,
//!    compact `report:refusals` & `report:claims`, active-refusal auto-expand), `SELECTED BODY`
//!    vs `LATEST BODY` header clarity, `ui.rust_edit` trailing-newline cursor placement, and
//!    `source:rust` / `source:rust:edit` horizontal scrolling without clipping.

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use crate::workbench::*;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use cadio_app::session::HandleInfo;
use cadio_app::session::{
    CommandError, ParamCheck, Registry, Session, UiSnapshot, builtin, program,
};
use cadio_model::{Plane, Point3, Tolerance, Vector3};

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use serde_json::Value;
use serde_json::json;

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn open_shell() -> (State, Mounted) {
    let ui = Mounted::sized(Workbench::new(), 1440., 900.);
    (ui.state.clone(), ui)
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn call_shell(
    ui: &mut Mounted,
    _state: &State,
    id: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, serde_json::Value> {
    ui.call(id, params)
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn press_shell(visual: &mut Mounted, handle: &State, name: &str) -> Result<Value, Value> {
    call_shell(visual, handle, "system.press", json!({ "name": name }))
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn snapshot(ui: &mut Mounted) -> Vec<HandleInfo> {
    ui.handles()
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn find_handle(visual: &mut Mounted, name: &str) -> HandleInfo {
    snapshot(visual)
        .into_iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn has_handle(visual: &mut Mounted, name: &str) -> bool {
    snapshot(visual).iter().any(|h| h.name == name)
}

#[test]
fn wave20_mirror_exact_brep_rebuild_undo_and_refusals() {
    let reg = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. Asymmetric L-profile positioned strictly in +X ([4..14] x [0..10]).
    let f1 = reg
        .call(
            "doc.create_profile",
            json!({
                "points": [[4.0, 0.0], [14.0, 0.0], [14.0, 4.0], [8.0, 4.0], [8.0, 10.0], [4.0, 10.0]],
                "below": 2.0,
                "above": 6.0
            }),
            &mut session,
            &ui,
        )
        .expect("asymmetric profile")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let vol1 = session.features()[0].volume().expect("f1 volume");

    // 2. Mirror across YZ plane (`origin: [0,0,0], normal: [1,0,0]`) via `doc.mirror`.
    let mirrored = reg
        .call(
            "doc.mirror",
            json!({ "id": f1, "name": "Left Bracket", "plane": "yz" }),
            &mut session,
            &ui,
        )
        .expect("doc.mirror")
        .result;
    let f2 = mirrored["id"].as_str().unwrap().to_owned();
    assert_eq!(mirrored["name"], json!("Left Bracket"));
    assert_eq!(session.features().len(), 2);

    let body2 = session.features()[1]
        .body
        .as_ref()
        .expect("mirrored body present");
    cadio_kernel::validate::validate(body2).expect("mirrored body validates");
    let tris2 = cadio_kernel::tessellate(body2, Tolerance::default()).expect("tessellate");
    assert!(
        cadio_kernel::tessellate::is_closed(&tris2),
        "mirrored mesh must be closed"
    );
    let vol2 = cadio_kernel::mass::volume(body2);
    assert!(
        (vol1 - vol2).abs() < 1e-4,
        "closed volume parity across mirror: {vol1} vs {vol2}"
    );
    // All mirrored vertices sit in -X ([-14..-4]).
    for vertex in &body2.vertices {
        assert!(
            vertex.point.x <= -4.0 + 1e-6 && vertex.point.x >= -14.0 - 1e-6,
            "expected reflected vertex in [-14, -4], got {:?}",
            vertex.point
        );
    }

    // 3. Upstream param edit (`doc.set_params`) rebuilds the mirrored body too!
    reg.call(
        "doc.set_params",
        json!({ "id": f1, "params": { "above": 12.0 } }),
        &mut session,
        &ui,
    )
    .expect("upstream param edit");
    let updated_vol1 = session.features()[0].volume().expect("updated vol1");
    let updated_vol2 = session.features()[1].volume().expect("updated vol2");
    assert!(
        (updated_vol1 - updated_vol2).abs() < 1e-4 && updated_vol1 > vol1,
        "upstream edit must rebuild mirrored body: {updated_vol1} vs {updated_vol2}"
    );

    // 4. Undo/redo `doc.mirror` cleanly in 1 step after reverting the param edit.
    assert!(session.undo()); // undoes set_params
    assert_eq!(session.features().len(), 2);
    assert!(session.undo()); // undoes doc.mirror in 1 step
    assert_eq!(session.features().len(), 1);
    assert!(session.redo());
    assert_eq!(session.features().len(), 2);
    assert_eq!(session.features()[1].id, f2);

    // 5. Save & replay round-trip preserves mirrored body.
    let saved = program::save(&session);
    let replayed = program::replay(&reg, &saved).expect("replay mirror");
    assert_eq!(replayed.features().len(), 2);
    assert!((replayed.features()[1].volume().unwrap() - vol1).abs() < 1e-4);

    // 6. Direct `Session::mirror_feature` works and refuses zero-length normal & missing source
    //    without mutating document.
    let rev_before = session.revision();
    let count_before = session.features().len();
    assert!(
        session
            .mirror_feature(
                "missing_id",
                None,
                Plane::new(
                    Point3::new(0.0, 0.0, 0.0),
                    Vector3::new(1.0, 0.0, 0.0),
                    Vector3::new(0.0, 1.0, 0.0),
                ),
            )
            .is_err()
    );
    assert!(
        session
            .mirror_feature(
                &f1,
                None,
                Plane {
                    origin: Point3::new(0.0, 0.0, 0.0),
                    normal: Vector3::new(0.0, 0.0, 0.0),
                    x_axis: Vector3::new(1.0, 0.0, 0.0),
                },
            )
            .is_err()
    );
    assert!(matches!(
        reg.call(
            "doc.mirror",
            json!({ "id": f1, "normal": [0.0, 0.0, 0.0] }),
            &mut session,
            &ui,
        )
        .unwrap_err(),
        CommandError::Refused(_)
    ));
    assert!(matches!(
        reg.call(
            "doc.mirror",
            json!({ "id": f1, "plane": "yz", "unknown_field": 1 }),
            &mut session,
            &ui,
        )
        .unwrap_err(),
        CommandError::UnknownParameter { .. }
    ));
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.features().len(), count_before);
}

#[test]
fn wave20_pattern_linear_and_circular_with_bom_and_one_step_undo() {
    let reg = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let def = reg
        .call(
            "doc.create_body",
            json!({ "width": 4.0, "height": 4.0, "below": 2.0, "above": 2.0 }),
            &mut session,
            &ui,
        )
        .expect("base body")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let def_vol = session.features()[0].volume().expect("def volume");
    let def_ptr = std::sync::Arc::as_ptr(session.features()[0].body.as_ref().unwrap());

    // 1. Linear pattern: 4 instances along +X starting at [10, 0, 0] with spacing 12.0.
    let lin = reg
        .call(
            "doc.pattern_linear",
            json!({
                "definition": def,
                "direction": [2.0, 0.0, 0.0],
                "count": 4,
                "spacing": 12.0,
                "offset": [10.0, 0.0, 0.0]
            }),
            &mut session,
            &ui,
        )
        .expect("pattern_linear")
        .result;
    assert_eq!(lin["count"], json!(4));
    assert_eq!(session.features().len(), 5);
    for (idx, feature) in session.features()[1..5].iter().enumerate() {
        assert_eq!(
            std::sync::Arc::as_ptr(feature.body.as_ref().unwrap()),
            def_ptr,
            "occurrences must share definition Arc<Body> without duplicating geometry"
        );
        let expected_x = 10.0 + (idx as f64) * 12.0;
        assert!((feature.placement.x - expected_x).abs() < 1e-6);
        assert!(feature.placement.y.abs() < 1e-6);
    }

    let bom1 = reg
        .call("observe.bom", json!({}), &mut session, &ui)
        .expect("bom linear")
        .result;
    assert_eq!(bom1[0]["definition"], json!(def));
    assert_eq!(bom1[0]["quantity"], json!(4));
    assert!(
        (bom1[0]["volume"].as_f64().unwrap() - def_vol * 4.0).abs() < 1e-4,
        "BOM volume must equal 4x definition volume"
    );

    // 1-step undo reverts all 4 occurrences, 1-step redo restores all 4.
    assert!(session.undo());
    assert_eq!(session.features().len(), 1);
    assert!(session.redo());
    assert_eq!(session.features().len(), 5);

    // 2. Circular pattern: 6 instances around Z axis over 360 deg.
    let circ = reg
        .call(
            "doc.pattern_circular",
            json!({
                "definition": def,
                "origin": [20.0, 0.0, 0.0],
                "axis": [0.0, 0.0, 1.0],
                "count": 6,
                "angle_degrees": 360.0
            }),
            &mut session,
            &ui,
        )
        .expect("pattern_circular")
        .result;
    assert_eq!(circ["count"], json!(6));
    assert_eq!(session.features().len(), 11);

    // Verify instance 1 (60 deg) and instance 3 (180 deg) spin and position around origin [20,0,0].
    let occ1 = &session.features()[6];
    assert!(
        (occ1.placement.spin - 60.0).abs() < 1e-4,
        "{:?}",
        occ1.placement
    );
    let occ3 = &session.features()[8];
    assert!(
        (occ3.placement.x - 40.0).abs() < 1e-4,
        "{:?}",
        occ3.placement
    );
    assert!(occ3.placement.y.abs() < 1e-4, "{:?}", occ3.placement);
    assert!(
        (occ3.placement.spin.abs() - 180.0).abs() < 1e-4,
        "{:?}",
        occ3.placement
    );

    let bom2 = reg
        .call("observe.bom", json!({}), &mut session, &ui)
        .expect("bom combined")
        .result;
    assert_eq!(bom2[0]["definition"], json!(def));
    assert_eq!(bom2[0]["quantity"], json!(10));
    assert!((bom2[0]["volume"].as_f64().unwrap() - def_vol * 10.0).abs() < 1e-4);

    // Save & replay round-trip preserves all 11 features.
    let saved = program::save(&session);
    let replayed = program::replay(&reg, &saved).expect("replay patterns");
    assert_eq!(replayed.features().len(), 11);

    // Invalid inputs refuse cleanly without mutating.
    let rev_before = session.revision();
    assert!(
        reg.call(
            "doc.pattern_linear",
            json!({ "definition": def, "direction": [0.0, 0.0, 0.0], "count": 2, "spacing": 5.0 }),
            &mut session,
            &ui,
        )
        .is_err()
    );
    assert!(
        reg.call(
            "doc.pattern_linear",
            json!({ "definition": def, "direction": [1.0, 0.0, 0.0], "count": 0, "spacing": 5.0 }),
            &mut session,
            &ui,
        )
        .is_err()
    );
    assert!(
        reg.call(
            "doc.pattern_circular",
            json!({ "definition": "missing", "origin": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0], "count": 4 }),
            &mut session,
            &ui,
        )
        .is_err()
    );
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.features().len(), 11);
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[test]
fn wave20_configurations_switcher_persistence_and_undo() {
    let (handle, mut visual) = open_shell();

    // Base parametric model: 20 x 10 x 10 box (`volume = 2000`) driven by `w = 20`.
    call_shell(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create_body");
    call_shell(
        &mut visual,
        &handle,
        "doc.set_parameter",
        json!({ "name": "w", "expr": "20" }),
    )
    .expect("set_parameter");
    call_shell(
        &mut visual,
        &handle,
        "doc.bind_parameter",
        json!({ "target": "f1.width", "expr": "w" }),
    )
    .expect("bind_parameter");

    // Empty configurations must NOT mount `inspector:configurations`.
    assert!(!has_handle(&mut visual, "inspector:configurations"));

    // Add two SKUs: `small` (w = 12) and `large` (w = 40).
    call_shell(
        &mut visual,
        &handle,
        "doc.set_configuration",
        json!({ "name": "small", "parameters": { "w": 12.0 }, "description": "Compact SKU" }),
    )
    .expect("set small");
    call_shell(
        &mut visual,
        &handle,
        "doc.set_configuration",
        json!({ "name": "large", "parameters": { "w": 40.0 }, "description": "Wide SKU" }),
    )
    .expect("set large");

    let obs = call_shell(&mut visual, &handle, "observe.configurations", json!({}))
        .expect("observe.configurations");
    assert_eq!(obs["active"], Value::Null);
    assert_eq!(obs["configurations"].as_array().unwrap().len(), 2);

    // Select `f1` and verify `CONFIGURATIONS` mounts above `PARAMETERS` without disturbing
    // the `< 20 px` gap between `param:roll` and `report:selected`!
    call_shell(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": "f1" }),
    )
    .expect("select f1");

    let cfg_box = find_handle(&mut visual, "inspector:configurations");
    let small_pill = find_handle(&mut visual, "inspector:config:small");
    let large_pill = find_handle(&mut visual, "inspector:config:large");
    let doc_params = find_handle(&mut visual, "inspector:parameters");
    let last_param = find_handle(&mut visual, "param:roll");
    let selected_hdr = find_handle(&mut visual, "report:selected");
    assert!(
        cfg_box.y + cfg_box.height <= doc_params.y + 1.0,
        "CONFIGURATIONS must mount above PARAMETERS: cfg={cfg_box:?}, params={doc_params:?}"
    );
    assert!(
        small_pill.width > 0.0 && large_pill.width > 0.0,
        "configuration pills must render with positive bounds"
    );
    let gap = selected_hdr.y - (last_param.y + last_param.height);
    assert!(
        gap < 20.0,
        "gap between param:roll and report:selected must stay < 20px (got {gap})"
    );

    // Activate `large` by pressing `inspector:config:large` pill -> volume updates 2000 -> 4000!
    press_shell(&mut visual, &handle, "inspector:config:large").expect("activate large pill");
    let report_large =
        call_shell(&mut visual, &handle, "observe.report", json!({})).expect("report large");
    assert!((report_large["volume"].as_f64().unwrap() - 4000.0).abs() < 1e-4);
    let obs_large =
        call_shell(&mut visual, &handle, "observe.configurations", json!({})).expect("obs large");
    assert_eq!(obs_large["active"], json!("large"));

    // Save & reload `.cadio` text -> `! config` & `! active_config` persist cleanly!
    let saved_text = {
        let shell = &mut *handle.borrow_mut();
        program::save(shell.session()).to_text()
    };
    assert!(
        saved_text.contains("! config small w=12 | \"Compact SKU\"\n"),
        "{saved_text}"
    );
    assert!(
        saved_text.contains("! config large w=40 | \"Wide SKU\"\n"),
        "{saved_text}"
    );
    assert!(
        saved_text.contains("! active_config large\n"),
        "{saved_text}"
    );
    let parsed = cadio_model::Document::parse(&saved_text).expect("parse saved");
    let replayed = program::replay(&strict_registry(), &parsed).expect("replay saved");
    assert_eq!(replayed.active_configuration(), Some("large"));
    assert_eq!(
        replayed.configurations()["large"].description.as_deref(),
        Some("Wide SKU")
    );
    assert!((replayed.features()[0].volume().unwrap() - 4000.0).abs() < 1e-4);

    // Activate `small` -> volume updates 4000 -> 1200; 1 undo reverts back to `large` (4000).
    call_shell(
        &mut visual,
        &handle,
        "doc.activate_configuration",
        json!({ "name": "small" }),
    )
    .expect("activate small");
    let vol_small =
        call_shell(&mut visual, &handle, "observe.report", json!({})).unwrap()["volume"]
            .as_f64()
            .unwrap();
    assert!((vol_small - 1200.0).abs() < 1e-4);

    call_shell(&mut visual, &handle, "doc.undo", json!({})).expect("undo activate");
    let vol_undone =
        call_shell(&mut visual, &handle, "observe.report", json!({})).unwrap()["volume"]
            .as_f64()
            .unwrap();
    assert!((vol_undone - 4000.0).abs() < 1e-4);

    // Removing the active `large` configuration clears `active` and restores base `w = 20` (vol=2000).
    let removed = call_shell(
        &mut visual,
        &handle,
        "doc.remove_configuration",
        json!({ "name": "large" }),
    )
    .expect("remove large");
    assert_eq!(removed["was_active"], json!(true));
    let vol_base = call_shell(&mut visual, &handle, "observe.report", json!({})).unwrap()["volume"]
        .as_f64()
        .unwrap();
    assert!((vol_base - 2000.0).abs() < 1e-4);

    // Unknown configuration activation refuses cleanly.
    assert!(
        call_shell(
            &mut visual,
            &handle,
            "doc.activate_configuration",
            json!({ "name": "nonexistent" }),
        )
        .is_err()
    );
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[test]
fn wave20_provenance_collapsible_selected_vs_latest_and_rust_workbench_polish() {
    let (handle, mut visual) = open_shell();

    // 1. Default `provenance_collapsed == true`, compact `report:refusals` & `report:claims`,
    //    no `report:refusal:0` until expanded or active refusal occurs.
    {
        let shell = &mut *handle.borrow_mut();
        assert!(shell.provenance_collapsed());
        assert!(shell.session().features().is_empty());
    };
    let toggle_btn = find_handle(&mut visual, "properties:provenance");
    assert!(toggle_btn.enabled);
    assert_eq!(toggle_btn.command.as_deref(), Some("ui.provenance_toggle"));
    let has_refusals = cadio_kernel::matrix()
        .into_iter()
        .any(|(_, support)| matches!(support, cadio_kernel::Support::Unsupported(_)));
    let claims_compact = find_handle(&mut visual, "report:claims");
    if has_refusals {
        let refusals_compact = find_handle(&mut visual, "report:refusals");
        assert!(
            claims_compact.y > refusals_compact.y,
            "claims must stack below refusals when collapsed"
        );
    }
    assert!(
        !has_handle(&mut visual, "report:refusal:0"),
        "individual refusal rows stay collapsed by default"
    );

    // Toggling `inspector:provenance_toggle` expands `PROVENANCE` (raising `report:claims` height
    // and exposing `report:refusal:0` when the matrix has unsupported entries), then collapses again.
    press_shell(&mut visual, &handle, "properties:provenance").expect("expand provenance");
    let claims_expanded = find_handle(&mut visual, "report:claims");
    assert!(
        claims_expanded.height > claims_compact.height,
        "expanding PROVENANCE renders multi-line supported claims: compact={claims_compact:?}, expanded={claims_expanded:?}"
    );
    if has_refusals {
        assert!(has_handle(&mut visual, "report:refusal:0"));
    }
    {
        let shell = &mut *handle.borrow_mut();
        assert!(!shell.provenance_collapsed());
    };
    press_shell(&mut visual, &handle, "properties:provenance").expect("collapse provenance");
    assert!(!has_handle(&mut visual, "report:refusal:0"));
    assert!(
        find_handle(&mut visual, "report:claims").height <= claims_compact.height + 1.0,
        "collapsing PROVENANCE restores compact claims chip"
    );
    {
        let shell = &mut *handle.borrow_mut();
        assert!(shell.provenance_collapsed());
    };

    // 2. `LATEST BODY` when falling back with no selection vs `SELECTED BODY` when selected.
    call_shell(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("f1");
    assert!(has_handle(&mut visual, "report:selected"));
    {
        let shell = &mut *handle.borrow_mut();
        assert_eq!(shell.session().features().last().unwrap().id, "f1");
    };
    call_shell(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": "f1" }),
    )
    .expect("select f1");
    {
        let shell = &mut *handle.borrow_mut();
        assert_eq!(shell.session().selected_feature_id(), Some("f1"));
    };

    // 3. Active refusal auto-expands `PROVENANCE` so `report:refusal:0` is visible even when
    //    `provenance_collapsed` is still `true`!
    call_shell(
        &mut visual,
        &handle,
        "ui.task",
        json!({ "command": "doc.fillet" }),
    )
    .expect("open fillet task");
    call_shell(
        &mut visual,
        &handle,
        "ui.task_param",
        json!({ "key": "radius", "value": 100.0 }),
    )
    .expect("oversize radius");
    call_shell(&mut visual, &handle, "ui.task_commit", json!({}))
        .expect_err("impossible fillet refuses");
    assert!(
        has_handle(&mut visual, "outcome:refusal_card"),
        "active refusal banner must appear"
    );
    assert!(
        find_handle(&mut visual, "report:claims").height > claims_compact.height,
        "active refusal must auto-expand PROVENANCE"
    );
    if has_refusals {
        assert!(
            has_handle(&mut visual, "report:refusal:0"),
            "active refusal must auto-expand PROVENANCE"
        );
    }
    call_shell(&mut visual, &handle, "ui.escape", json!({})).expect("clear refusal");

    // 4. Rust DSL workbench polish:
    //    - `source:rust` renders single-line long lines (`whitespace_nowrap` + `overflow_x_scroll`)
    //    - `ui.rust_edit` trims a single trailing `\n` / `\r\n` so cursor lands at end of last code line.
    let long_dsl = concat!(
        "// Very long comment line to verify horizontal scroll without wrapping or clipping: ",
        "0123456789_ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz_0123456789\n",
        "use cadio_design::Part;\n",
        "pub fn plate() -> Part {\n",
        "    Part::new(\"plate\").box_(\"base\", 20.0, 10.0, 5.0, 5.0)\n",
        "}\n"
    );
    call_shell(
        &mut visual,
        &handle,
        "doc.apply_rust_dsl",
        json!({ "source": long_dsl }),
    )
    .expect("apply long dsl");
    call_shell(
        &mut visual,
        &handle,
        "ui.source_mode",
        json!({ "mode": "rust" }),
    )
    .expect("switch to rust mode");

    let source_rust = find_handle(&mut visual, "source:rust");
    let line1_ro = find_handle(&mut visual, "source:rust:line:1");
    assert!(
        line1_ro.height <= 26.0,
        "read-only line 1 must stay single-line (no wrap): {line1_ro:?}"
    );
    assert!(
        line1_ro.width > source_rust.width,
        "long line must extend horizontally inside overflow_x_scroll without clipping: line={line1_ro:?}, container={source_rust:?}"
    );

    let row_id = visual.node("source:rust:line:1");
    let scroller = visual.node("source:horizontal");
    let core = visual.core_mut();
    let before = core.measure(row_id).unwrap().page.x;
    core.set_scroll_offset(
        scroller,
        nsh_core::prelude::point(nsh_core::prelude::px(80.), nsh_core::prelude::px(0.)),
        0,
    );
    assert!(
        (before.0 - core.measure(row_id).unwrap().page.x.0 - 80.).abs() < 1.,
        "a platform scroll moves the actual source row"
    );
    // Enter `ui.rust_edit` from snapshot (ends with `\n`): buffer trims trailing `\n`, cursor at end of line 5 (`}`).
    call_shell(
        &mut visual,
        &handle,
        "ui.rust_edit",
        json!({ "active": true }),
    )
    .expect("enter rust_edit from snapshot");
    let source_edit = find_handle(&mut visual, "source:rust:edit");
    assert!(
        !visual.has("source:rust:line:1"),
        "The native editor owns editing and its scroll views"
    );
    assert!(
        !visual.horizontal_scroll_ranges(&source_edit).is_empty(),
        "the mounted editor scrolls its long line horizontally inside {source_edit:?}"
    );
    {
        let shell = &mut *handle.borrow_mut();
        assert!(!shell.displayed_source().ends_with('\n'));
        assert_eq!(shell.displayed_source().lines().count(), 5);
        assert_eq!(shell.displayed_source().lines().last().unwrap().len(), 1);
    };

    // Also verify CRLF trailing newline trimming on explicit `text`.
    call_shell(
        &mut visual,
        &handle,
        "ui.rust_edit",
        json!({ "active": true, "text": "let a = 1.0;\r\nlet b = 2.0;\r\n" }),
    )
    .expect("enter rust_edit with CRLF");
    {
        let shell = &mut *handle.borrow_mut();
        assert_eq!(shell.displayed_source(), "let a = 1.0;\r\nlet b = 2.0;");
        assert_eq!(shell.displayed_source().lines().count(), 2);
    };
}
