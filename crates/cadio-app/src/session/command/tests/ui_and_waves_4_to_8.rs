use super::super::ParamCheck;
use super::registry;
use crate::session::{CommandError, Session, UiSnapshot};
use serde_json::json;

#[test]
fn doc_set_hidden_toggles_visibility_forgets_selection_and_undoes() {
    use crate::session::Group;
    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let cmd = registry
        .get("doc.set_hidden")
        .expect("doc.set_hidden registered");
    assert_eq!(cmd.group, Group::Modify);
    assert!(cmd.records);
    assert_eq!(cmd.selection_param, Some("id"));
    assert!(!cmd.on_tile);

    registry
        .call("doc.create_body", json!({}), &mut session, &ui)
        .expect("kernel body created");
    registry
        .call("doc.fixture_add_body", json!({}), &mut session, &ui)
        .expect("fixture body created");
    registry
        .call(
            "select.entity",
            json!({ "entity": "f1" }),
            &mut session,
            &ui,
        )
        .expect("f1 selected");
    assert_eq!(session.selected_feature_ids(), vec!["f1"]);
    assert!(
        session.scene().iter().all(|entity| entity.visible),
        "both bodies start visible"
    );

    let depth_before_hide = session.undo_depth();
    let hidden = registry
        .call(
            "doc.set_hidden",
            json!({ "id": "f1", "hidden": true }),
            &mut session,
            &ui,
        )
        .expect("hide succeeds");
    assert_eq!(hidden.result["id"], json!("f1"));
    assert_eq!(hidden.result["hidden"], json!(true));
    assert!(session.features()[0].hidden);
    assert_eq!(session.undo_depth(), depth_before_hide + 1);
    assert!(
        session.selected_feature_ids().is_empty(),
        "hiding a selected feature forgets its selection"
    );
    assert!(
        session.view().selection().picks().is_empty(),
        "selection picks are cleared"
    );
    let f1_scene = session
        .scene()
        .into_iter()
        .find(|entity| entity.id.to_string() == "f1")
        .expect("f1 remains in scene");
    assert!(!f1_scene.visible, "hidden kernel body is not visible");

    // Repeating the same value does not add another undo checkpoint.
    let rev_after_hide = session.revision();
    let depth_after_hide = session.undo_depth();
    registry
        .call(
            "doc.set_hidden",
            json!({ "id": "f1", "hidden": true }),
            &mut session,
            &ui,
        )
        .expect("idempotent hide succeeds");
    assert_eq!(session.undo_depth(), depth_after_hide);
    assert_eq!(session.revision(), rev_after_hide);

    // Fixture bodies also honor `hidden` in `scene()`.
    registry
        .call(
            "doc.set_hidden",
            json!({ "id": "f2", "hidden": true }),
            &mut session,
            &ui,
        )
        .expect("hide fixture succeeds");
    let f2_scene = session
        .scene()
        .into_iter()
        .find(|entity| entity.id.to_string() == "f2")
        .expect("f2 remains in scene");
    assert!(!f2_scene.visible, "hidden fixture body is not visible");

    // Undo restores f2, then f1.
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo f2 hide");
    assert!(!session.features()[1].hidden);
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo f1 hide");
    assert!(!session.features()[0].hidden);
    assert!(
        session
            .scene()
            .into_iter()
            .find(|entity| entity.id.to_string() == "f1")
            .expect("f1 in scene")
            .visible,
        "undo restores f1 visibility in scene"
    );

    let err = registry
        .call(
            "doc.set_hidden",
            json!({ "id": "missing", "hidden": true }),
            &mut session,
            &ui,
        )
        .expect_err("missing id must refuse");
    assert!(
        matches!(err, CommandError::Refused(ref msg) if msg.contains("no feature `missing`")),
        "unexpected error: {err:?}"
    );
}

#[test]
fn doc_rename_feature_trims_undoes_refuses_blank_and_exposes_task_fields() {
    use crate::session::Group;
    use crate::session::params::{TaskFieldKind, seed_task_params, task_fields};

    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let cmd = registry
        .get("doc.rename_feature")
        .expect("doc.rename_feature registered");
    assert_eq!(cmd.group, Group::Modify);
    assert!(cmd.records);
    assert_eq!(cmd.selection_param, Some("id"));
    assert!(!cmd.on_tile);

    registry
        .call("doc.create_body", json!({}), &mut session, &ui)
        .expect("body created");
    let original_name = session.features()[0].name.clone();

    let seeded = seed_task_params(cmd, session.features(), &["f1".to_owned()], None);
    assert_eq!(seeded["id"], json!("f1"));
    let fields = task_fields(&registry, "doc.rename_feature", &seeded);
    let keys: Vec<&str> = fields.iter().map(|field| field.key.as_str()).collect();
    assert_eq!(keys, ["id", "name"]);
    assert_eq!(
        fields[0].kind,
        TaskFieldKind::Entity {
            slot: 0,
            optional: false,
        }
    );
    assert_eq!(
        fields[1].kind,
        TaskFieldKind::Text {
            value: String::new(),
            is_path: false,
            optional: false,
        }
    );

    let depth_before = session.undo_depth();
    let renamed = registry
        .call(
            "doc.rename_feature",
            json!({ "id": "f1", "name": "  Mounting Plate  " }),
            &mut session,
            &ui,
        )
        .expect("rename succeeds");
    assert_eq!(renamed.result["name"], json!("Mounting Plate"));
    assert_eq!(session.features()[0].name, "Mounting Plate");
    assert_eq!(session.undo_depth(), depth_before + 1);

    // Renaming to the same trimmed name creates no checkpoint.
    let depth_same = session.undo_depth();
    let rev_same = session.revision();
    registry
        .call(
            "doc.rename_feature",
            json!({ "id": "f1", "name": "Mounting Plate" }),
            &mut session,
            &ui,
        )
        .expect("no-op rename succeeds");
    assert_eq!(session.undo_depth(), depth_same);
    assert_eq!(session.revision(), rev_same);

    // Blank names are refused without mutating state.
    let blank = registry
        .call(
            "doc.rename_feature",
            json!({ "id": "f1", "name": "   \t\n  " }),
            &mut session,
            &ui,
        )
        .expect_err("blank name must refuse");
    assert!(
        matches!(blank, CommandError::Refused(ref msg) if msg.contains("cannot be empty")),
        "unexpected error: {blank:?}"
    );
    assert_eq!(session.features()[0].name, "Mounting Plate");
    assert_eq!(session.revision(), rev_same);

    // Missing feature refuses.
    let missing = registry
        .call(
            "doc.rename_feature",
            json!({ "id": "missing", "name": "Valid" }),
            &mut session,
            &ui,
        )
        .expect_err("missing id must refuse");
    assert!(
        matches!(missing, CommandError::Refused(ref msg) if msg.contains("no feature `missing`")),
        "unexpected error: {missing:?}"
    );

    // Undo restores the original name.
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo rename");
    assert_eq!(session.features()[0].name, original_name);
}

#[test]
fn sketch_toggle_snap_and_ui_tree_menu_validate_without_side_effects() {
    use crate::session::Group;

    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let snap_cmd = registry
        .get("sketch.toggle_snap")
        .expect("sketch.toggle_snap registered");
    assert_eq!(snap_cmd.group, Group::Document);
    assert!(!snap_cmd.records);
    assert!(!snap_cmd.on_tile);

    let menu_cmd = registry
        .get("ui.tree_menu")
        .expect("ui.tree_menu registered");
    assert_eq!(menu_cmd.group, Group::System);
    assert!(!menu_cmd.records);
    assert!(!menu_cmd.on_tile);
    assert_eq!(
        menu_cmd
            .result_schema()
            .get("additionalProperties")
            .and_then(|v| v.as_bool()),
        Some(false),
        "ui.tree_menu result schema must be closed"
    );

    registry
        .call("doc.create_body", json!({}), &mut session, &ui)
        .expect("body created");
    registry
        .call(
            "select.entity",
            json!({ "entity": "f1" }),
            &mut session,
            &ui,
        )
        .expect("f1 selected");

    let before = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.features().to_vec(),
        session.selected_feature_ids(),
    );

    let snap = registry
        .call("sketch.toggle_snap", json!({}), &mut session, &ui)
        .expect("sketch.toggle_snap succeeds");
    assert_eq!(snap.result, json!({ "toggle": true }));

    let menu = registry
        .call("ui.tree_menu", json!({ "id": "f1" }), &mut session, &ui)
        .expect("ui.tree_menu succeeds for existing feature");
    assert_eq!(menu.result, json!({ "open": true, "id": "f1" }));

    let missing = registry
        .call(
            "ui.tree_menu",
            json!({ "id": "missing" }),
            &mut session,
            &ui,
        )
        .expect_err("ui.tree_menu refuses missing id");
    assert!(
        matches!(missing, CommandError::Refused(ref msg) if msg.contains("no feature `missing`")),
        "unexpected error: {missing:?}"
    );

    let after = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.features().to_vec(),
        session.selected_feature_ids(),
    );
    assert_eq!(
        before, after,
        "sketch.toggle_snap and ui.tree_menu must not mutate session state"
    );
}

#[test]
fn ui_task_accepts_optional_params() {
    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let cmd = registry.get("ui.task").expect("ui.task registered");
    let schema = cmd.params_schema();
    let required: Vec<&str> = schema
        .get("required")
        .and_then(|value| value.as_array())
        .map(|items| items.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    assert_eq!(required, ["command"]);
    assert!(
        schema
            .get("properties")
            .and_then(|props| props.get("params"))
            .is_some(),
        "ui.task schema must declare `params`: {schema}"
    );

    let without_params = registry
        .call(
            "ui.task",
            json!({ "command": "doc.shell" }),
            &mut session,
            &ui,
        )
        .expect("ui.task without params works");
    assert_eq!(
        without_params.result,
        json!({ "open": true, "command": "doc.shell" })
    );

    let with_params = registry
        .call(
            "ui.task",
            json!({
                "command": "doc.rename_feature",
                "params": { "id": "f1", "name": "Plate" }
            }),
            &mut session,
            &ui,
        )
        .expect("ui.task with params object works");
    assert_eq!(
        with_params.result,
        json!({ "open": true, "command": "doc.rename_feature" })
    );

    let with_null = registry
        .call(
            "ui.task",
            json!({ "command": "doc.shell", "params": null }),
            &mut session,
            &ui,
        )
        .expect("ui.task with null params works");
    assert_eq!(
        with_null.result,
        json!({ "open": true, "command": "doc.shell" })
    );

    let non_object = registry
        .call(
            "ui.task",
            json!({ "command": "doc.shell", "params": "invalid" }),
            &mut session,
            &ui,
        )
        .expect_err("ui.task refuses non-object params");
    assert!(matches!(non_object, CommandError::InvalidParams(_)));

    let unknown_key = registry
        .call(
            "ui.task",
            json!({ "command": "doc.shell", "extra": 1 }),
            &mut session,
            &ui,
        )
        .expect_err("ui.task refuses unknown keys");
    assert!(matches!(unknown_key, CommandError::UnknownParameter { .. }));
}

#[test]
fn wave4_ribbon_cleanup_presets_and_source_toggle_metadata() {
    use crate::session::Group;

    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    for id in [
        "doc.union",
        "doc.subtract",
        "doc.intersect",
        "doc.delete_feature",
        "doc.open",
        "view.style_next",
        "select.hover",
        "select.at",
    ] {
        let cmd = registry
            .get(id)
            .unwrap_or_else(|| panic!("`{id}` must remain registered"));
        assert!(
            !cmd.on_tile,
            "`{id}` is redundant or pointer-only and must be off_tile"
        );
    }

    // Programmatic callers can still invoke off-tile boolean/style aliases.
    let style_cycle = registry
        .call("view.style_next", json!({}), &mut session, &ui)
        .expect("view.style_next remains callable");
    assert_eq!(style_cycle.result["changed"], json!(true));

    let text_cmd = registry
        .get("ui.toggle_text")
        .expect("ui.toggle_text registered");
    assert!(
        text_cmd.on_tile,
        "ui.toggle_text must be on_tile for Inspect ribbon"
    );
    assert_eq!(text_cmd.short, "Source");
    assert_eq!(text_cmd.group, Group::Observe);

    let filter_cmd = registry
        .get("select.filter")
        .expect("select.filter registered");
    let preset_values: Vec<&str> = filter_cmd.presets.iter().map(|p| p.value).collect();
    assert_eq!(preset_values, ["both", "faces", "edges"]);
    let preset_labels: Vec<&str> = filter_cmd.presets.iter().map(|p| p.label).collect();
    assert_eq!(preset_labels, ["All", "Faces", "Edges"]);

    assert_eq!(registry.get("doc.undo").unwrap().short, "Undo");
    assert_eq!(registry.get("doc.export_step").unwrap().short, "STEP");
    assert_eq!(registry.get("doc.export_stl").unwrap().short, "STL");
    assert_eq!(registry.get("doc.combine_union").unwrap().short, "Union");
    assert_eq!(registry.get("doc.delete_features").unwrap().short, "Delete");
}

#[test]
fn ui_tab_validates_canonicalizes_and_leaves_session_untouched() {
    use crate::session::Group;

    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let tab_cmd = registry.get("ui.tab").expect("ui.tab registered");
    assert_eq!(tab_cmd.group, Group::System);
    assert!(!tab_cmd.records);
    assert!(!tab_cmd.on_tile);
    assert_eq!(
        tab_cmd
            .result_schema()
            .get("additionalProperties")
            .and_then(|v| v.as_bool()),
        Some(false),
        "ui.tab result schema must be closed"
    );

    let before = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.features().len(),
    );

    for (raw, expected) in [
        ("view", "View"),
        ("  Inspect ", "Inspect"),
        ("MODEL", "Model"),
    ] {
        let outcome = registry
            .call("ui.tab", json!({ "tab": raw }), &mut session, &ui)
            .unwrap_or_else(|e| panic!("ui.tab(`{raw}`) failed: {e}"));
        assert_eq!(outcome.result, json!({ "tab": expected }));
    }

    let refused = registry
        .call("ui.tab", json!({ "tab": "Sketch" }), &mut session, &ui)
        .expect_err("unknown tab must refuse");
    assert!(
        matches!(refused, CommandError::Refused(ref msg) if msg.contains("unknown ribbon tab"))
    );

    let after = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.features().len(),
    );
    assert_eq!(before, after, "ui.tab must not mutate session");
}

#[test]
fn wave6_projection_normal_to_section_zoom_measure_and_viewport_menu_commands() {
    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session.view_mut().set_viewport(800.0, 600.0);

    // 1. Projection toggle & explicit setting.
    let res = registry
        .call("view.projection", json!({}), &mut session, &ui)
        .expect("toggle projection");
    assert_eq!(res.result["projection"], json!("orthographic"));
    let ui_info = registry
        .call("observe.ui", json!({}), &mut session, &ui)
        .expect("observe.ui");
    assert_eq!(ui_info.result["projection"], json!("orthographic"));

    // 2. view.normal_to refuses cleanly without a planar face selection.
    let err = registry
        .call("view.normal_to", json!({}), &mut session, &ui)
        .expect_err("normal_to refuses empty selection");
    assert!(matches!(err, CommandError::Refused(_)));

    // Build a box and align to a face via explicit (entity, index).
    let created = registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("box");
    let body_id = created.result["id"].as_str().unwrap().to_owned();
    let frame = session
        .selected_planar_face(Some((&body_id, 0)))
        .expect("face 0 planar");
    let res = registry
        .call(
            "view.normal_to",
            json!({ "entity": body_id, "index": 0 }),
            &mut session,
            &ui,
        )
        .expect("normal_to explicit face");
    assert_eq!(res.result["projection"], json!("orthographic"));
    let eye_dir = (session.view().camera().eye() - session.view().camera().target())
        .normalize()
        .unwrap();
    let expected = cadio_viewer::Vec3::new(
        frame.normal.x as f32,
        frame.normal.y as f32,
        frame.normal.z as f32,
    );
    assert!(eye_dir.dot(expected) > 0.999);

    // 3. Cursor-pinned view.zoom shifts camera target when off-centre cursor provided.
    let before_target = session.view().camera().target();
    registry
        .call(
            "view.zoom",
            json!({ "factor": 0.5, "x": 650.0, "y": 150.0 }),
            &mut session,
            &ui,
        )
        .expect("cursor zoom");
    assert_ne!(session.view().camera().target(), before_target);

    // 4. Live section plane centers at scene midpoint and supports axis/offset/flip.
    let sec = registry
        .call("view.section", json!({}), &mut session, &ui)
        .expect("enable section");
    assert_eq!(sec.result["enabled"], json!(true));
    assert_eq!(sec.result["axis"], json!("z"));
    assert_ne!(session.view().section().clip_plane_equation(), [0.0; 4]);

    let sec_x = registry
        .call(
            "view.section",
            json!({ "axis": "x", "offset": 4.0, "flip": true }),
            &mut session,
            &ui,
        )
        .expect("update section");
    assert_eq!(sec_x.result["axis"], json!("x"));
    assert_eq!(sec_x.result["offset"], json!(4.0));
    assert_eq!(sec_x.result["flip"], json!(true));

    // 5. Measure & viewport menu commands leave document revision unchanged.
    let rev_before = session.revision();
    registry
        .call(
            "select.face",
            json!({ "entity": body_id, "index": 0 }),
            &mut session,
            &ui,
        )
        .expect("select face");
    let m = registry
        .call("observe.measure", json!({}), &mut session, &ui)
        .expect("observe.measure");
    assert_eq!(m.result["kind"], json!("face"));
    let t = registry
        .call("ui.toggle_measure", json!({}), &mut session, &ui)
        .expect("ui.toggle_measure");
    assert_eq!(t.result["open"], json!(true));
    let vm = registry
        .call(
            "ui.viewport_menu",
            json!({ "x": 300.0, "y": 240.0 }),
            &mut session,
            &ui,
        )
        .expect("ui.viewport_menu");
    assert_eq!(vm.result["open"], json!(true));
    assert_eq!(session.revision(), rev_before);
}

#[test]
fn wave7_sketch_on_face_and_tool_plane_undo_input_commands() {
    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. No selection -> on_face: true refuses cleanly; absent defaults to xy.
    let err = registry
        .call(
            "sketch.begin",
            json!({ "on_face": true }),
            &mut session,
            &ui,
        )
        .expect_err("on_face without face selection refuses");
    assert!(matches!(err, CommandError::Refused(_)));

    let default_begin = registry
        .call("sketch.begin", json!({}), &mut session, &ui)
        .expect("default sketch.begin");
    assert_eq!(default_begin.result["plane"], json!("xy"));
    assert_eq!(default_begin.result["tool"], json!("line"));
    assert_eq!(default_begin.result["at"], json!(0.0));
    assert_eq!(default_begin.result["face"], json!(null));

    // 2. Select cardinal planar face -> sketch.begin resolves plane, offset at, and face ref.
    let created = registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("box");
    let body_id = created.result["id"].as_str().unwrap().to_owned();
    let top_idx = {
        let body = session.features()[0].body.as_ref().unwrap();
        body.shells[0]
            .faces
            .iter()
            .enumerate()
            .find_map(|(i, f)| match body.surface(f.surface) {
                Some(cadio_model::SurfaceDef::Plane { normal, origin })
                    if normal.z.abs() > 0.9 && origin.z > 0.0 =>
                {
                    Some(i)
                }
                _ => None,
            })
            .expect("+z face")
    };
    registry
        .call(
            "select.face",
            json!({ "entity": body_id, "index": top_idx }),
            &mut session,
            &ui,
        )
        .expect("select +z face");
    let on_face = registry
        .call(
            "sketch.begin",
            json!({ "on_face": true, "tool": "rectangle" }),
            &mut session,
            &ui,
        )
        .expect("on_face begin");
    assert_eq!(on_face.result["plane"], json!("xy"));
    assert_eq!(on_face.result["tool"], json!("rect"));
    assert_eq!(on_face.result["at"], json!(5.0));
    assert_eq!(
        on_face.result["face"],
        json!(format!("{body_id}/face/{top_idx}"))
    );

    // 3. New sketch commands validate closed schemas and leave session revision unchanged.
    let rev = session.revision();
    let tool = registry
        .call(
            "sketch.tool",
            json!({ "tool": "Circle" }),
            &mut session,
            &ui,
        )
        .expect("sketch.tool");
    assert_eq!(tool.result["tool"], json!("circle"));
    let bad_tool = registry
        .call(
            "sketch.tool",
            json!({ "tool": "spline" }),
            &mut session,
            &ui,
        )
        .expect_err("unknown tool refused");
    assert!(matches!(bad_tool, CommandError::InvalidParams(_)));

    let plane = registry
        .call("sketch.plane", json!({ "plane": "XZ" }), &mut session, &ui)
        .expect("sketch.plane");
    assert_eq!(plane.result["plane"], json!("xz"));
    let bad_plane = registry
        .call("sketch.plane", json!({ "plane": "ab" }), &mut session, &ui)
        .expect_err("bad plane refused");
    assert!(matches!(bad_plane, CommandError::InvalidParams(_)));

    let undo = registry
        .call("sketch.undo_point", json!({}), &mut session, &ui)
        .expect("sketch.undo_point");
    assert_eq!(undo.result["undone"], json!(true));

    let inp = registry
        .call(
            "sketch.input",
            json!({ "value": "8x4", "commit": false }),
            &mut session,
            &ui,
        )
        .expect("sketch.input");
    assert_eq!(
        inp.result,
        json!({ "accepted": true, "value": "8x4", "commit": false })
    );
    let bad_inp = registry
        .call(
            "sketch.input",
            json!({ "value": "1, 2, 3" }),
            &mut session,
            &ui,
        )
        .expect_err("3-component input refused");
    assert!(matches!(bad_inp, CommandError::InvalidParams(_)));

    let hov = registry
        .call(
            "sketch.hover",
            json!({ "x": 120.0, "y": 80.0 }),
            &mut session,
            &ui,
        )
        .expect("sketch.hover");
    assert_eq!(hov.result, json!({ "open": true, "hover": [120.0, 80.0] }));
    assert_eq!(session.revision(), rev);
}

#[test]
fn wave8_marquee_and_manipulation_commands() {
    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session.view_mut().set_viewport(800.0, 600.0);

    // 1. Tile vs off-tile & closed result schemas.
    assert!(registry.get("select.box_mode").unwrap().on_tile);
    for id in [
        "select.box",
        "ui.gizmo_mode",
        "ui.gizmo_drag",
        "ui.task_preview",
        "ui.task_slot",
    ] {
        let cmd = registry.get(id).expect("Wave 8 command registered");
        assert!(!cmd.on_tile, "`{id}` must be off_tile");
        assert_eq!(
            cmd.result_schema()
                .get("additionalProperties")
                .and_then(|v| v.as_bool()),
            Some(false),
            "`{id}` result schema must be closed"
        );
    }

    // 2. Closed-schema rejection tests on Wave 8 commands.
    let bad_slot = registry
        .call("ui.task_slot", json!({ "key": "   " }), &mut session, &ui)
        .expect_err("empty key refused");
    assert!(matches!(bad_slot, CommandError::InvalidParams(_)));

    let bad_drag = registry
        .call(
            "ui.gizmo_drag",
            json!({ "handle": "", "delta": 1.0 }),
            &mut session,
            &ui,
        )
        .expect_err("empty handle refused");
    assert!(matches!(bad_drag, CommandError::InvalidParams(_)));

    let mode = registry
        .call(
            "ui.gizmo_mode",
            json!({ "mode": "move" }),
            &mut session,
            &ui,
        )
        .expect("ui.gizmo_mode");
    assert_eq!(mode.result, json!({ "mode": "move" }));

    let prev = registry
        .call(
            "ui.task_preview",
            json!({ "enabled": false }),
            &mut session,
            &ui,
        )
        .expect("ui.task_preview");
    assert_eq!(prev.result, json!({ "open": false }));

    // 3. select.box Window vs Crossing & Edges filter batching on two bodies.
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
            json!({ "id": f2, "x": 35.0 }),
            &mut session,
            &ui,
        )
        .expect("place f2 apart");
    registry
        .call("view.fit", json!({}), &mut session, &ui)
        .expect("fit");

    let rev = session.revision();
    // Window strictly around f1 while grazing toward f2's center.
    let f1_pts: Vec<cadio_viewer::Point2> = session.scene()[0]
        .faces
        .iter()
        .flatten()
        .filter_map(|p| {
            session
                .view()
                .camera()
                .project(*p, session.view().viewport())
                .map(|proj| proj.screen)
        })
        .collect();
    let min_x = f1_pts.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
    let min_y = f1_pts.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
    let max_y = f1_pts.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max);
    let f2_mid = session
        .view()
        .camera()
        .project(
            cadio_viewer::Vec3::new(35.0, 0.0, 0.0),
            session.view().viewport(),
        )
        .unwrap()
        .screen;

    let win = registry
        .call(
            "select.box",
            json!({
                "x0": min_x - 4.0,
                "y0": min_y - 4.0,
                "x1": f2_mid.x,
                "y1": max_y + 4.0,
                "additive": false
            }),
            &mut session,
            &ui,
        )
        .expect("select.box window");
    assert!(!win.result["picks"].as_array().unwrap().is_empty());
    assert!(
        win.result["picks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["entity"] == json!(f1))
    );

    // Crossing over the same rect grabs both f1 and f2.
    let cross = registry
        .call(
            "select.box",
            json!({
                "x0": f2_mid.x,
                "y0": max_y + 4.0,
                "x1": min_x - 4.0,
                "y1": min_y - 4.0,
                "additive": false
            }),
            &mut session,
            &ui,
        )
        .expect("select.box crossing");
    let cross_entities: std::collections::BTreeSet<String> = cross.result["picks"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["entity"].as_str().map(str::to_owned))
        .collect();
    assert!(cross_entities.contains(&f1) && cross_entities.contains(&f2));

    // Edges filter + Crossing across f1 mid-height in Top view (where +Z vertical edges
    // span vertically on screen) grabs all 4 vertical fillet edges cleanly.
    registry
        .call("view.named", json!({ "name": "top" }), &mut session, &ui)
        .expect("top view");
    registry
        .call(
            "select.filter",
            json!({ "filter": "edges" }),
            &mut session,
            &ui,
        )
        .expect("edges filter");
    let top_pts: Vec<cadio_viewer::Point2> = session.scene()[0]
        .faces
        .iter()
        .flatten()
        .filter_map(|p| {
            session
                .view()
                .camera()
                .project(*p, session.view().viewport())
                .map(|proj| proj.screen)
        })
        .collect();
    let t_min_x = top_pts.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
    let t_max_x = top_pts
        .iter()
        .map(|p| p.x)
        .fold(f32::NEG_INFINITY, f32::max);
    let t_min_y = top_pts.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
    let t_max_y = top_pts
        .iter()
        .map(|p| p.y)
        .fold(f32::NEG_INFINITY, f32::max);
    let mid_y = (t_min_y + t_max_y) * 0.5;
    let edge_res = registry
        .call(
            "select.box",
            json!({
                "x0": t_max_x + 4.0,
                "y0": mid_y + 2.0,
                "x1": t_min_x - 4.0,
                "y1": mid_y - 2.0,
                "additive": false
            }),
            &mut session,
            &ui,
        )
        .expect("select.box edges");
    assert_eq!(edge_res.result["picks"].as_array().unwrap().len(), 4);
    assert_eq!(session.selected_vertical_edges(&f1).unwrap().len(), 4);
    assert_eq!(session.revision(), rev);
}
