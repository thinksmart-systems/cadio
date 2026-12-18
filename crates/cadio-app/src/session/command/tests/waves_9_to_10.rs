use super::super::ParamCheck;
use super::registry;
use crate::session::{CommandError, Session, UiSnapshot};
use serde_json::json;

#[test]
fn wave9_material_presets_rotate_gizmo_mode_and_gizmo_set() {
    use crate::session::Group;
    use crate::session::{MaterialPreset, ViewState};

    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. ViewState::material defaults to Clay and returns whether it changed.
    let mut view_state = ViewState::default();
    assert_eq!(view_state.material(), MaterialPreset::Clay);
    assert!(!view_state.set_material(MaterialPreset::Clay));
    assert!(view_state.set_material(MaterialPreset::Slate));
    assert_eq!(view_state.material(), MaterialPreset::Slate);
    assert!(!view_state.set_material(MaterialPreset::Slate));

    // 2. view.material metadata, closed schemas, and 4 presets.
    let mat_cmd = registry
        .get("view.material")
        .expect("view.material registered");
    assert_eq!(mat_cmd.group, Group::Display);
    assert_eq!(mat_cmd.short, "Material");
    assert_eq!(mat_cmd.label, "Switch viewport studio material preset");
    assert!(!mat_cmd.records);
    assert_eq!(
        mat_cmd
            .result_schema()
            .get("additionalProperties")
            .and_then(|v| v.as_bool()),
        Some(false),
        "view.material result schema must be closed"
    );
    let presets: Vec<(&str, &str, &str)> = mat_cmd
        .presets
        .iter()
        .map(|p| (p.label, p.key, p.value))
        .collect();
    assert_eq!(
        presets,
        [
            ("Clay", "material", "clay"),
            ("Aluminum", "material", "aluminum"),
            ("Slate", "material", "slate"),
            ("Acrylic", "material", "acrylic"),
        ]
    );

    // Build a body so document revision, dirty flag, and undo stack are non-empty.
    registry
        .call("doc.create_body", json!({}), &mut session, &ui)
        .expect("create body");
    let before = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );

    let ui_before = registry
        .call("observe.ui", json!({}), &mut session, &ui)
        .expect("observe.ui before");
    assert_eq!(ui_before.result["material"], json!("clay"));

    // Selecting the active Clay preset reports changed = false.
    let same = registry
        .call(
            "view.material",
            json!({ "material": "clay" }),
            &mut session,
            &ui,
        )
        .expect("view.material clay");
    assert_eq!(same.result, json!({ "material": "clay", "changed": false }));

    for (word, expected) in [
        ("aluminum", MaterialPreset::Aluminum),
        ("slate", MaterialPreset::Slate),
        ("acrylic", MaterialPreset::Acrylic),
        ("clay", MaterialPreset::Clay),
    ] {
        let switched = registry
            .call(
                "view.material",
                json!({ "material": word }),
                &mut session,
                &ui,
            )
            .unwrap_or_else(|e| panic!("view.material `{word}` failed: {e}"));
        assert_eq!(
            switched.result,
            json!({ "material": word, "changed": true })
        );
        assert_eq!(session.view().material(), expected);
        assert_eq!(expected.label(), word);

        let repeated = registry
            .call(
                "view.material",
                json!({ "material": word }),
                &mut session,
                &ui,
            )
            .unwrap_or_else(|e| panic!("repeat view.material `{word}` failed: {e}"));
        assert_eq!(
            repeated.result,
            json!({ "material": word, "changed": false })
        );

        let observed = registry
            .call("observe.ui", json!({}), &mut session, &ui)
            .expect("observe.ui");
        assert_eq!(observed.result["material"], json!(word));
    }

    let bad_material = registry
        .call(
            "view.material",
            json!({ "material": "gold" }),
            &mut session,
            &ui,
        )
        .expect_err("unknown material rejected");
    assert!(matches!(bad_material, CommandError::InvalidParams(_)));

    let extra_material = registry
        .call(
            "view.material",
            json!({ "material": "clay", "extra": 1 }),
            &mut session,
            &ui,
        )
        .expect_err("unknown param rejected");
    assert!(matches!(
        extra_material,
        CommandError::UnknownParameter { .. }
    ));

    let after = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );
    assert_eq!(
        before, after,
        "view.material must not mutate document or undo stack"
    );

    // 3. ui.gizmo_mode supports `rotate` and updated help text.
    let mode_cmd = registry
        .get("ui.gizmo_mode")
        .expect("ui.gizmo_mode registered");
    assert_eq!(
        mode_cmd.label,
        "Switch or cycle 3D direct manipulation gizmo mode (dimension, move, rotate, off)"
    );
    let rotate_mode = registry
        .call(
            "ui.gizmo_mode",
            json!({ "mode": "rotate" }),
            &mut session,
            &ui,
        )
        .expect("ui.gizmo_mode rotate");
    assert_eq!(rotate_mode.result, json!({ "mode": "rotate" }));

    // 4. ui.gizmo_set metadata, closed schema, and validation.
    let set_cmd = registry
        .get("ui.gizmo_set")
        .expect("ui.gizmo_set registered");
    assert_eq!(set_cmd.group, Group::System);
    assert!(!set_cmd.on_tile);
    assert!(!set_cmd.records);
    assert_eq!(
        set_cmd.label,
        "Set an active 3D viewport gizmo handle to an exact numeric value"
    );
    assert_eq!(
        set_cmd
            .result_schema()
            .get("additionalProperties")
            .and_then(|v| v.as_bool()),
        Some(false),
        "ui.gizmo_set result schema must be closed"
    );

    for bad in [
        json!({ "handle": "", "value": 10.0 }),
        json!({ "handle": "   ", "value": 10.0 }),
        json!({ "handle": "gizmo:above", "value": "ten" }),
        json!({ "handle": "gizmo:above", "value": null }),
        json!({ "handle": "gizmo:above" }),
    ] {
        let err = registry
            .call("ui.gizmo_set", bad.clone(), &mut session, &ui)
            .unwrap_err();
        assert!(
            matches!(err, CommandError::InvalidParams(_)),
            "expected InvalidParams for {bad}, got {err:?}"
        );
    }

    let extra_set = registry
        .call(
            "ui.gizmo_set",
            json!({ "handle": "gizmo:rotate:z", "value": 45.0, "snap": true }),
            &mut session,
            &ui,
        )
        .expect_err("unknown param on ui.gizmo_set rejected");
    assert!(matches!(extra_set, CommandError::UnknownParameter { .. }));

    let set_ok = registry
        .call(
            "ui.gizmo_set",
            json!({ "handle": "gizmo:rotate:z", "value": 45.0 }),
            &mut session,
            &ui,
        )
        .expect("valid ui.gizmo_set call");
    assert_eq!(
        set_ok.result,
        json!({ "handle": "gizmo:rotate:z", "applied": false })
    );

    let after_gizmo = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );
    assert_eq!(
        before, after_gizmo,
        "ui.gizmo_mode and ui.gizmo_set must not mutate document directly"
    );
}

#[test]
fn wave10_schemas_off_tile_and_sketch_command_contracts() {
    use crate::session::Group;

    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. All new Wave 10 commands are off_tile, non-recording, and have closed param & result schemas.
    let expected = [
        ("ui.isolate", Group::View),
        ("ui.unisolate", Group::View),
        ("view.zoom_feature", Group::Orient),
        ("view.explode", Group::Display),
        ("observe.clash", Group::Observe),
        ("sketch.edit", Group::Document),
        ("sketch.move_vertex", Group::Document),
        ("sketch.construction", Group::Document),
        ("sketch.offset", Group::Document),
        ("sketch.project_edges", Group::Document),
        ("sketch.select_segment", Group::Document),
        ("sketch.constrain", Group::Document),
    ];
    for (id, group) in expected {
        let cmd = registry
            .get(id)
            .unwrap_or_else(|| panic!("Wave 10 command `{id}` missing"));
        assert!(!cmd.on_tile, "`{id}` must be off_tile");
        assert!(!cmd.records, "`{id}` must not record");
        assert_eq!(cmd.group, group, "group mismatch for `{id}`");
        assert_eq!(
            cmd.params_schema()
                .get("additionalProperties")
                .and_then(|v| v.as_bool()),
            Some(false),
            "`{id}` params schema must be closed"
        );
        assert_eq!(
            cmd.result_schema()
                .get("additionalProperties")
                .and_then(|v| v.as_bool()),
            Some(false),
            "`{id}` result schema must be closed"
        );
    }

    // 2. sketch.tool supports `center_rect` and `slot` alongside `line`, `rect`, `circle`.
    for (raw, canonical) in [
        ("line", "line"),
        ("rect", "rect"),
        ("circle", "circle"),
        ("center_rect", "center_rect"),
        ("Center-Rect", "center_rect"),
        ("slot", "slot"),
    ] {
        let res = registry
            .call("sketch.tool", json!({ "tool": raw }), &mut session, &ui)
            .unwrap_or_else(|e| panic!("sketch.tool `{raw}` failed: {e}"));
        assert_eq!(res.result["tool"], json!(canonical));
    }
    let bad_tool = registry
        .call(
            "sketch.tool",
            json!({ "tool": "spline" }),
            &mut session,
            &ui,
        )
        .expect_err("unknown sketch tool refused");
    assert!(matches!(bad_tool, CommandError::InvalidParams(_)));

    // 3. Create profile on an offset plane (with arc + scaled width/height) plus non-profile features.
    let prof_id = registry
        .call(
            "doc.create_profile",
            json!({
                "points": [[0.0, 0.0], [10.0, 0.0], [10.0, 4.0], [0.0, 4.0]],
                "arcs": [{ "after": 2, "through": [5.0, 9.0] }],
                "width": 20.0,
                "height": 8.0,
                "below": 2.0,
                "above": 6.0,
                "plane": "xy",
                "at": 5.0
            }),
            &mut session,
            &ui,
        )
        .expect("profile")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let box_id = registry
        .call(
            "doc.create_body",
            json!({ "width": 12.0, "height": 8.0, "below": 2.0, "above": 4.0 }),
            &mut session,
            &ui,
        )
        .expect("box")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let cyl_id = registry
        .call(
            "doc.create_cylinder",
            json!({ "radius": 3.0, "height": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("cyl")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let occ_id = registry
        .call(
            "doc.occurrence",
            json!({ "definition": box_id, "x": 30.0 }),
            &mut session,
            &ui,
        )
        .expect("occ")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let fix_id = session.add_fixture_body(None);

    let before = (session.revision(), session.undo_depth(), session.is_dirty());

    // sketch.edit succeeds on CREATE_PROFILE and returns scaled contour + plane + at + depth.
    let edited = registry
        .call("sketch.edit", json!({ "id": prof_id }), &mut session, &ui)
        .expect("sketch.edit on profile");
    assert_eq!(edited.result["open"], json!(true));
    assert_eq!(edited.result["id"], json!(prof_id));
    assert_eq!(edited.result["plane"], json!("xy"));
    assert_eq!(edited.result["at"], json!(5.0));
    assert_eq!(edited.result["depth"], json!(8.0));
    let pts = edited.result["points"].as_array().unwrap();
    assert_eq!(pts.len(), 4);
    assert_eq!(edited.result["arcs"].as_array().unwrap().len(), 1);
    let min_x = pts
        .iter()
        .map(|p| p[0].as_f64().unwrap())
        .fold(f64::INFINITY, f64::min);
    let max_x = pts
        .iter()
        .map(|p| p[0].as_f64().unwrap())
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (max_x - min_x - 20.0).abs() < 1e-6,
        "scaled width 20: {pts:?}"
    );

    // Negative controls on sketch.edit: unknown, box, cylinder, occurrence, fixture.
    for (bad_id, expect_part) in [
        ("missing", "no feature `missing`"),
        (box_id.as_str(), "doc.create_body"),
        (cyl_id.as_str(), "doc.create_cylinder"),
        (occ_id.as_str(), "doc.occurrence"),
        (fix_id.as_str(), "fixture"),
    ] {
        let err = registry
            .call("sketch.edit", json!({ "id": bad_id }), &mut session, &ui)
            .expect_err("non-profile edit must refuse");
        assert!(
            matches!(err, CommandError::Refused(ref msg) if msg.contains(expect_part)),
            "for `{bad_id}` got {err:?}"
        );
    }

    // sketch.move_vertex, sketch.construction, sketch.offset, sketch.project_edges, sketch.select_segment.
    let mv = registry
        .call(
            "sketch.move_vertex",
            json!({ "index": 1, "x": 15.0, "y": -2.0 }),
            &mut session,
            &ui,
        )
        .expect("move_vertex");
    assert_eq!(mv.result, json!({ "index": 1, "x": 15.0, "y": -2.0 }));
    let bad_mv = registry
        .call(
            "sketch.move_vertex",
            json!({ "index": 0, "x": "nan", "y": 0.0 }),
            &mut session,
            &ui,
        )
        .expect_err("non-finite vertex refused");
    assert!(matches!(bad_mv, CommandError::InvalidParams(_)));

    let con = registry
        .call(
            "sketch.construction",
            json!({ "enabled": true }),
            &mut session,
            &ui,
        )
        .expect("construction");
    assert_eq!(con.result, json!({ "enabled": true }));

    let off = registry
        .call(
            "sketch.offset",
            json!({ "distance": -2.5 }),
            &mut session,
            &ui,
        )
        .expect("offset");
    assert_eq!(off.result, json!({ "distance": -2.5, "applied": false }));
    let zero_off = registry
        .call(
            "sketch.offset",
            json!({ "distance": 0.0 }),
            &mut session,
            &ui,
        )
        .expect_err("zero offset refused");
    assert!(matches!(zero_off, CommandError::Refused(_)));

    let proj = registry
        .call(
            "sketch.project_edges",
            json!({ "entity": occ_id }),
            &mut session,
            &ui,
        )
        .expect("project the visible placement of the box");
    assert_eq!(proj.result["entity"], json!(occ_id));
    let bad_proj = registry
        .call(
            "sketch.project_edges",
            json!({ "entity": "missing" }),
            &mut session,
            &ui,
        )
        .expect_err("unknown project target refused");
    assert!(matches!(bad_proj, CommandError::Refused(_)));

    registry
        .call(
            "doc.set_hidden",
            json!({ "id": cyl_id, "hidden": true }),
            &mut session,
            &ui,
        )
        .expect("hide cylinder");
    let hidden_proj = registry
        .call(
            "sketch.project_edges",
            json!({ "entity": cyl_id }),
            &mut session,
            &ui,
        )
        .expect_err("hidden project target refused");
    assert!(matches!(hidden_proj, CommandError::Refused(_)));

    let sel = registry
        .call(
            "sketch.select_segment",
            json!({ "segment": 2 }),
            &mut session,
            &ui,
        )
        .expect("select_segment");
    assert_eq!(sel.result, json!({ "segment": 2, "clear": false }));
    let bad_sel = registry
        .call(
            "sketch.select_segment",
            json!({ "segment": 2, "clear": true }),
            &mut session,
            &ui,
        )
        .expect_err("contradictory segment+clear refused");
    assert!(matches!(bad_sel, CommandError::InvalidParams(_)));

    // sketch.constrain positive and negative controls.
    for payload in [
        json!({ "kind": "horizontal", "segment": 0 }),
        json!({ "kind": "vertical", "segment": 1 }),
        json!({ "kind": "equal", "segment": 0, "other_segment": 2 }),
        json!({ "kind": "concentric", "segment": 0, "other_segment": 1 }),
        json!({ "kind": "concentric", "segment": 0, "projected_index": 0 }),
        json!({ "kind": "distance", "segment": 0, "value": 10.0 }),
        json!({ "kind": "distance", "points": [0, 2], "value": 14.14 }),
    ] {
        let res = registry
            .call("sketch.constrain", payload.clone(), &mut session, &ui)
            .unwrap_or_else(|e| panic!("sketch.constrain {payload} failed: {e}"));
        assert!(res.result["status"].is_string());
    }
    for bad in [
        json!({ "kind": "equal", "segment": 1, "other_segment": 1 }),
        json!({ "kind": "concentric", "segment": 2, "other_segment": 2 }),
        json!({ "kind": "concentric", "segment": 0, "other_segment": 1, "projected_index": 0 }),
        json!({ "kind": "distance", "segment": 0, "value": 0.0 }),
        json!({ "kind": "distance", "segment": 0, "value": -3.0 }),
        json!({ "kind": "distance", "segment": 0 }),
        json!({ "kind": "distance", "points": [1, 1], "value": 5.0 }),
        json!({ "kind": "horizontal", "segment": 0, "value": 4.0 }),
    ] {
        let err = registry
            .call("sketch.constrain", bad.clone(), &mut session, &ui)
            .unwrap_err();
        assert!(
            matches!(err, CommandError::Refused(_)),
            "expected Refused for {bad}, got {err:?}"
        );
    }

    // observe.sketch remains backward-compatible and includes Wave 10 telemetry fields.
    let obs = registry
        .call("observe.sketch", json!({}), &mut session, &ui)
        .expect("observe.sketch");
    assert_eq!(obs.result["sketches"][0]["id"], json!(prof_id));
    assert_eq!(obs.result["constraints"], json!([]));
    assert_eq!(obs.result["construction"], json!(0));
    assert_eq!(obs.result["projected"], json!(0));
    assert_eq!(obs.result["edit_target"], json!(null));
    let obs_bad = registry
        .call("observe.sketch", json!({ "id": box_id }), &mut session, &ui)
        .expect_err("non-profile observe.sketch refused");
    assert!(matches!(obs_bad, CommandError::Refused(_)));

    // Note: doc.set_hidden incremented revision/undo once earlier; verify sketch.* did not mutate beyond it.
    assert_eq!(session.revision(), before.0 + 1);
    assert_eq!(session.undo_depth(), before.1 + 1);
}

#[test]
fn wave10_isolate_zoom_feature_radial_explode_and_interference_caching() {
    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session.view_mut().set_viewport(800.0, 600.0);

    // 1. Build 3 bodies: f1 at origin, f2 hidden at x=40, f3 visible at x=80.
    let f1 = registry
        .call(
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("f1")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let f2 = registry
        .call(
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("f2")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": f2, "x": 40.0 }),
            &mut session,
            &ui,
        )
        .expect("place f2");
    registry
        .call(
            "doc.set_hidden",
            json!({ "id": f2, "hidden": true }),
            &mut session,
            &ui,
        )
        .expect("hide f2");
    let f3 = registry
        .call(
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("f3")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": f3, "x": 80.0 }),
            &mut session,
            &ui,
        )
        .expect("place f3");

    // Non-geometry doc.fit feature (disabled once checked, kept for negative isolate/zoom checks).
    let fit_id = registry
        .call(
            "doc.fit",
            json!({ "a": f1, "b": f3, "declared": 0.0 }),
            &mut session,
            &ui,
        )
        .expect("fit")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let before_doc = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );

    // 2. Entity bounds & isolate/unisolate without mutating document or feature.hidden.
    let f3_bounds = session.entity_bounds(&f3).expect("f3 bounds");
    assert!((f3_bounds.center().x - 80.0).abs() < 1e-4);
    assert_eq!(
        session.entity_bounds(&f2),
        None,
        "hidden f2 has no visible bounds"
    );

    let iso = registry
        .call("ui.isolate", json!({ "id": f1 }), &mut session, &ui)
        .expect("isolate f1");
    assert_eq!(iso.result, json!({ "isolated": f1 }));
    assert_eq!(
        registry
            .call("observe.ui", json!({}), &mut session, &ui)
            .unwrap()
            .result["isolated"],
        json!(f1)
    );
    let scene_iso = session.scene();
    assert!(
        scene_iso
            .iter()
            .find(|e| e.id.to_string() == f1)
            .unwrap()
            .visible
    );
    assert!(
        !scene_iso
            .iter()
            .find(|e| e.id.to_string() == f2)
            .unwrap()
            .visible
    );
    assert!(
        !scene_iso
            .iter()
            .find(|e| e.id.to_string() == f3)
            .unwrap()
            .visible
    );
    assert_eq!(session.scene_bounds(), session.entity_bounds(&f1));

    // Explode with <= 1 visible body produces zero offset!
    registry
        .call(
            "view.explode",
            json!({ "factor": 100.0 }),
            &mut session,
            &ui,
        )
        .expect("explode while 1 body visible");
    assert_eq!(
        session.entity_bounds(&f1).unwrap().center(),
        cadio_viewer::Vec3::ZERO
    );

    let uniso = registry
        .call("ui.unisolate", json!({}), &mut session, &ui)
        .expect("unisolate");
    assert_eq!(uniso.result, json!({ "isolated": null }));
    registry
        .call("view.explode", json!({ "factor": 0.0 }), &mut session, &ui)
        .expect("reset explode");
    let scene_restored = session.scene();
    assert!(
        scene_restored
            .iter()
            .find(|e| e.id.to_string() == f1)
            .unwrap()
            .visible
    );
    assert!(
        !scene_restored
            .iter()
            .find(|e| e.id.to_string() == f2)
            .unwrap()
            .visible
    );
    assert!(
        scene_restored
            .iter()
            .find(|e| e.id.to_string() == f3)
            .unwrap()
            .visible
    );

    // Negative controls for ui.isolate.
    for bad in ["missing", fit_id.as_str()] {
        let err = registry
            .call("ui.isolate", json!({ "id": bad }), &mut session, &ui)
            .expect_err("invalid isolate target refused");
        assert!(matches!(err, CommandError::Refused(_)));
    }

    // 3. view.zoom_feature frames target entity bounds and refuses invalid targets.
    let zoomed = registry
        .call("view.zoom_feature", json!({ "id": f3 }), &mut session, &ui)
        .expect("zoom_feature f3");
    assert!((zoomed.result["target"][0].as_f64().unwrap() - 80.0).abs() < 1e-3);

    for bad in ["missing", fit_id.as_str(), f2.as_str()] {
        let err = registry
            .call("view.zoom_feature", json!({ "id": bad }), &mut session, &ui)
            .expect_err("invalid zoom target refused");
        assert!(matches!(err, CommandError::Refused(_)));
    }

    // 4. Radial explode (50% and 100%) moves f1 left (< 0) and f3 right (> 80) without mutating placement.
    let nominal_f1_x = session.entity_bounds(&f1).unwrap().center().x;
    let nominal_f3_x = session.entity_bounds(&f3).unwrap().center().x;
    let exp50 = registry
        .call("view.explode", json!({ "factor": 50.0 }), &mut session, &ui)
        .expect("explode 50");
    assert_eq!(exp50.result, json!({ "factor": 50.0, "open": true }));
    assert_eq!(
        registry
            .call("observe.ui", json!({}), &mut session, &ui)
            .unwrap()
            .result["explode"],
        json!(50.0)
    );
    let f1_50_x = session.entity_bounds(&f1).unwrap().center().x;
    let f3_50_x = session.entity_bounds(&f3).unwrap().center().x;
    assert!(f1_50_x < nominal_f1_x, "f1 moved outward left: {f1_50_x}");
    assert!(f3_50_x > nominal_f3_x, "f3 moved outward right: {f3_50_x}");

    registry
        .call(
            "view.explode",
            json!({ "factor": 100.0 }),
            &mut session,
            &ui,
        )
        .expect("explode 100");
    let f1_100_x = session.entity_bounds(&f1).unwrap().center().x;
    let f3_100_x = session.entity_bounds(&f3).unwrap().center().x;
    assert!(f1_100_x < f1_50_x);
    assert!(f3_100_x > f3_50_x);

    registry
        .call("view.explode", json!({ "factor": 0.0 }), &mut session, &ui)
        .expect("explode 0");
    assert!((session.entity_bounds(&f1).unwrap().center().x - nominal_f1_x).abs() < 1e-6);
    assert!((session.entity_bounds(&f3).unwrap().center().x - nominal_f3_x).abs() < 1e-6);

    for bad_factor in [json!(-0.1), json!(100.1), json!(1e40)] {
        let err = registry
            .call(
                "view.explode",
                json!({ "factor": bad_factor }),
                &mut session,
                &ui,
            )
            .expect_err("out-of-range explode rejected");
        assert!(matches!(err, CommandError::InvalidParams(_)));
        assert_eq!(session.view().explode(), 0.0);
    }

    let after_doc = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );
    assert_eq!(
        before_doc, after_doc,
        "isolate, zoom_feature, and explode must not mutate document, placements, or undo"
    );

    // 5. Interference evaluation: coincident bodies explode deterministically & report clash, then clear on separation.
    let mut clash_session = Session::new();
    let a = registry
        .call(
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut clash_session,
            &ui,
        )
        .expect("a")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let b = registry
        .call(
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut clash_session,
            &ui,
        )
        .expect("b")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Place `b` overlapping `a` at origin (coincident centroid C -> tests golden-angle explode fallback too!).
    registry
        .call(
            "doc.place",
            json!({ "id": b, "x": 0.0 }),
            &mut clash_session,
            &ui,
        )
        .expect("overlap at origin");

    // Coincident explode separates both bodies deterministically.
    registry
        .call(
            "view.explode",
            json!({ "factor": 100.0 }),
            &mut clash_session,
            &ui,
        )
        .expect("explode coincident");
    let ca = clash_session.entity_bounds(&a).unwrap().center();
    let cb = clash_session.entity_bounds(&b).unwrap().center();
    assert!(
        (ca - cb).length() > 1.0,
        "golden-angle fallback separates coincident bodies"
    );
    registry
        .call(
            "view.explode",
            json!({ "factor": 0.0 }),
            &mut clash_session,
            &ui,
        )
        .expect("reset explode");

    // highlight: false does not mutate ViewState clash highlight.
    let dry = registry
        .call(
            "observe.clash",
            json!({ "highlight": false }),
            &mut clash_session,
            &ui,
        )
        .expect("dry clash check");
    assert_eq!(dry.result["highlighted"], json!(false));
    assert_eq!(dry.result["entities"], json!([a, b]));
    assert!(clash_session.interfering_entities().is_empty());

    // Default highlight enables ViewState clash highlight and reports colliding pair.
    let clash = registry
        .call("observe.clash", json!({}), &mut clash_session, &ui)
        .expect("highlighted clash check");
    assert_eq!(clash.result["highlighted"], json!(true));
    assert_eq!(clash.result["entities"], json!([a, b]));
    assert_eq!(clash.result["clashes"].as_array().unwrap().len(), 1);
    assert_eq!(
        clash_session.interfering_entities(),
        vec![a.clone(), b.clone()]
    );
    assert_eq!(
        clash_session.interfering_entities(),
        vec![a.clone(), b.clone()]
    );

    // Separating `b` clear of `a` clears interfering_entities deterministically.
    registry
        .call(
            "doc.place",
            json!({ "id": b, "x": 30.0 }),
            &mut clash_session,
            &ui,
        )
        .expect("separate b");
    assert!(clash_session.interfering_entities().is_empty());

    // doc.fit on overlapping pair also reports interference until separated.
    registry
        .call(
            "doc.place",
            json!({ "id": b, "x": 4.0 }),
            &mut clash_session,
            &ui,
        )
        .expect("overlap again");
    registry
        .call(
            "doc.fit",
            json!({ "a": a, "b": b, "declared": 0.0 }),
            &mut clash_session,
            &ui,
        )
        .expect("doc.fit");
    assert_eq!(
        clash_session.interfering_entities(),
        vec![a.clone(), b.clone()]
    );

    // doc.new and doc.open reset isolated, explode, clash_highlight, and clash_entities.
    let tmp_path =
        std::env::temp_dir().join(format!("cadio-wave10-reset-{}.cadio", std::process::id()));
    let tmp_str = tmp_path.to_string_lossy().into_owned();
    registry
        .call(
            "doc.save",
            json!({ "path": tmp_str }),
            &mut clash_session,
            &ui,
        )
        .expect("doc.save");
    registry
        .call("ui.isolate", json!({ "id": a }), &mut clash_session, &ui)
        .expect("isolate");
    registry
        .call(
            "view.explode",
            json!({ "factor": 42.0 }),
            &mut clash_session,
            &ui,
        )
        .expect("explode");
    registry
        .call("observe.clash", json!({}), &mut clash_session, &ui)
        .expect("clash");
    assert_eq!(clash_session.view().isolated(), Some(a.as_str()));
    assert_eq!(clash_session.view().explode(), 42.0);
    assert!(clash_session.view().clash_highlight());

    registry
        .call(
            "doc.open",
            json!({ "path": tmp_str, "discard": true }),
            &mut clash_session,
            &ui,
        )
        .expect("doc.open");
    let _ = std::fs::remove_file(&tmp_path);
    assert_eq!(clash_session.view().isolated(), None);
    assert_eq!(clash_session.view().explode(), 0.0);
    assert!(!clash_session.view().clash_highlight());
    assert!(clash_session.view().clash_entities().is_empty());

    registry
        .call("ui.isolate", json!({ "id": a }), &mut clash_session, &ui)
        .expect("isolate");
    registry
        .call(
            "view.explode",
            json!({ "factor": 42.0 }),
            &mut clash_session,
            &ui,
        )
        .expect("explode");
    registry
        .call("observe.clash", json!({}), &mut clash_session, &ui)
        .expect("clash");
    registry
        .call(
            "doc.new",
            json!({ "discard": true }),
            &mut clash_session,
            &ui,
        )
        .expect("doc.new");
    assert_eq!(clash_session.view().isolated(), None);
    assert_eq!(clash_session.view().explode(), 0.0);
    assert!(!clash_session.view().clash_highlight());
    assert!(clash_session.view().clash_entities().is_empty());
}
