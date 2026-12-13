use serde_json::json;

use super::{ParamCheck, Registry};
use crate::session::builtin;
use crate::session::{CommandError, Session, UiSnapshot};

fn registry(mode: ParamCheck) -> Registry {
    Registry::new(builtin()).with_mode(mode)
}

#[test]
fn every_command_declares_a_closed_object_schema() {
    let registry = registry(ParamCheck::Off);
    assert!(
        !registry.commands().is_empty(),
        "the shell registers at least one command"
    );

    for command in registry.commands() {
        let params = command.params_schema();
        assert_eq!(
            params.get("type").and_then(|t| t.as_str()),
            Some("object"),
            "command `{}` must declare an object parameter schema, got {params}",
            command.id
        );
        assert_eq!(
            params.get("additionalProperties").and_then(|p| p.as_bool()),
            Some(false),
            "command `{}` must close its parameter object, got {params}",
            command.id
        );
        assert!(
            command.result_schema().is_object(),
            "command `{}` must declare a result schema",
            command.id
        );
    }
}

#[test]
fn unknown_parameters_are_suggested_then_refused() {
    let mut session = Session::new();
    let ui = UiSnapshot::default();

    let advisory = registry(ParamCheck::Advisory)
        .call(
            "doc.create_body",
            json!({ "nam": "body" }),
            &mut session,
            &ui,
        )
        .expect("advisory mode runs the call");
    assert!(
        advisory
            .warnings
            .iter()
            .any(|warning| warning.contains("did you mean `name`")),
        "warnings name the closest parameter: {:?}",
        advisory.warnings
    );

    let before = session.revision();
    let refused = registry(ParamCheck::Strict)
        .call(
            "doc.create_body",
            json!({ "nam": "body" }),
            &mut session,
            &ui,
        )
        .expect_err("strict mode refuses the call");
    assert!(refused.to_string().contains("unknown parameter `nam`"));
    assert_eq!(session.revision(), before, "a refused call changes nothing");
}

#[test]
fn observe_verbs_change_nothing() {
    let mut session = Session::new();
    session.add_fixture_body(None);
    let ui = UiSnapshot {
        agent_open: false,
        agent: crate::agent::AgentState::default(),
        capture: None,
        text_open: false,
        text_source: String::new(),
        theme: "dark",
        handles: vec![crate::session::HandleInfo {
            name: "toolbar:doc.create_body".to_owned(),
            x: 0.,
            y: 0.,
            width: 10.,
            height: 10.,
            command: Some("doc.create_body".to_owned()),
            params: None,
            enabled: true,
        }],
        ..Default::default()
    };

    let before = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );

    for id in [
        "observe.document",
        "observe.ui",
        "observe.measure",
        "observe.handles",
        "system.commands",
    ] {
        registry(ParamCheck::Strict)
            .call(id, json!({}), &mut session, &ui)
            .unwrap_or_else(|error| panic!("`{id}` failed: {error}"));
    }

    let after = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );
    assert_eq!(before, after, "observation must not touch the document");
}

#[test]
fn created_ids_are_reported_and_never_reused() {
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = registry(ParamCheck::Strict);

    let first = registry
        .call("doc.create_body", json!({}), &mut session, &ui)
        .unwrap();
    assert_eq!(first.result["id"], json!("f1"));

    let second = registry
        .call("doc.create_body", json!({}), &mut session, &ui)
        .unwrap();
    assert_eq!(second.result["id"], json!("f2"));

    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .unwrap();
    assert_eq!(session.features().len(), 1, "undo removes the second body");

    let third = registry
        .call("doc.create_body", json!({}), &mut session, &ui)
        .unwrap();
    assert_eq!(
        third.result["id"],
        json!("f2"),
        "undo rolls numbering back with the document"
    );

    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .unwrap();
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .unwrap();
    let fourth = registry
        .call("doc.create_body", json!({}), &mut session, &ui)
        .unwrap();
    assert_eq!(
        fourth.result["id"],
        json!("f1"),
        "only undo reuses an identity"
    );
}

#[test]
fn one_command_is_one_undo_step() {
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = registry(ParamCheck::Strict);

    assert_eq!(session.undo_depth(), 0);
    registry
        .call("doc.create_body", json!({}), &mut session, &ui)
        .unwrap();
    assert_eq!(session.undo_depth(), 1);
    registry
        .call(
            "doc.create_body",
            json!({ "name": "Second" }),
            &mut session,
            &ui,
        )
        .unwrap();
    assert_eq!(session.undo_depth(), 2);

    let undone = registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .unwrap();
    assert_eq!(undone.result["changed"], json!(true));
    assert_eq!(session.features().len(), 1);

    let redone = registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .unwrap();
    assert_eq!(redone.result["changed"], json!(true));
    assert_eq!(session.features().len(), 2);
}

#[test]
fn the_same_command_gives_the_same_outcome_from_every_entry_point() {
    // The command bar, the palette, a key and a remote caller all reach a
    // command through `Registry::call`, so equivalence is a property of the
    // signature rather than of three implementations. One test still pins it.
    let params = json!({ "name": "From any caller" });
    let mut first = Session::new();
    let mut second = Session::new();
    let ui = UiSnapshot::default();
    let registry = registry(ParamCheck::Strict);

    let a = registry
        .call("doc.create_body", params.clone(), &mut first, &ui)
        .unwrap();
    let b = registry
        .call("doc.create_body", params, &mut second, &ui)
        .unwrap();
    assert_eq!(a.result, b.result);
    assert_eq!(first.features(), second.features());
    assert_eq!(first.revision(), second.revision());
}

#[test]
fn unknown_commands_are_reported_not_ignored() {
    let mut session = Session::new();
    let error = registry(ParamCheck::Off)
        .call(
            "doc.does_not_exist",
            json!({}),
            &mut session,
            &UiSnapshot::default(),
        )
        .expect_err("an unregistered id is an error");
    assert!(error.to_string().contains("unknown command"));
    assert_eq!(error.to_json()["kind"], json!("unknown_command"));
}

#[test]
fn a_tile_command_runs_without_parameters() {
    // Anything the ribbon shows runs with `{}`, so a tile is never a control
    // that fails for want of input it cannot collect.
    let registry = Registry::new(builtin());
    let mut session = Session::new();
    let ui = UiSnapshot {
        agent_open: false,
        agent: crate::agent::AgentState::default(),
        capture: None,
        text_open: false,
        text_source: String::new(),
        theme: "dark",
        handles: Vec::new(),
        viewport: Some([0.0, 0.0, 1000.0, 700.0]),
        camera: None,
        grid: true,
        display: crate::session::DisplayStyle::default(),
        bom_open: false,
        diff_open: false,
        measure_open: false,
        ..UiSnapshot::default()
    };

    for command in registry.commands() {
        // A command offered as presets is run with a preset's parameters, not
        // with none: that is the tile a person would press.
        let params = match command.presets.first() {
            Some(preset) => preset.params(),
            None if command.requires_params() => continue,
            None => serde_json::json!({}),
        };
        let outcome = registry.call(command.id, params, &mut session, &ui);
        if let Err(CommandError::InvalidParams(message)) = outcome {
            panic!(
                "`{}` is shown on a tile but needs parameters: {message}",
                command.id
            );
        }
    }
}

#[test]
fn no_command_id_is_registered_twice() {
    let registry = registry(ParamCheck::Off);
    let mut seen = std::collections::BTreeSet::new();
    let mut duplicates = Vec::new();
    for command in registry.commands() {
        if !seen.insert(command.id) {
            duplicates.push(command.id);
        }
    }
    assert!(
        duplicates.is_empty(),
        "duplicate command ids registered: {duplicates:?}"
    );
}

#[test]
fn unavailable_reason_agrees_with_availability() {
    use super::Group;
    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let assert_consistent = |session: &Session| {
        for command in registry.commands() {
            assert_eq!(
                command.available(session),
                command.unavailable_reason(session).is_none(),
                "availability mismatch for `{}`",
                command.id
            );
        }
    };

    // Empty document
    let mut session = Session::new();
    assert_consistent(&session);
    assert_eq!(
        registry
            .get("doc.undo")
            .unwrap()
            .unavailable_reason(&session),
        Some("nothing to undo")
    );
    assert_eq!(
        registry
            .get("doc.redo")
            .unwrap()
            .unavailable_reason(&session),
        Some("nothing to redo")
    );
    assert_eq!(
        registry
            .get("doc.commit_body")
            .unwrap()
            .unavailable_reason(&session),
        Some("no feature is being built")
    );
    for id in ["doc.fillet", "doc.shell", "doc.fit", "doc.boolean"] {
        assert_eq!(
            registry.get(id).unwrap().unavailable_reason(&session),
            Some("add a body first"),
            "`{id}` requires a document body"
        );
    }
    assert_eq!(
        registry
            .get("doc.delete_feature")
            .unwrap()
            .unavailable_reason(&session),
        Some("select one body")
    );
    assert_eq!(
        registry
            .get("doc.delete_features")
            .unwrap()
            .unavailable_reason(&session),
        Some("select at least one body")
    );
    assert_eq!(
        registry
            .get("doc.create_body")
            .unwrap()
            .unavailable_reason(&session),
        None
    );

    // Pending feature
    registry
        .call("doc.begin_body", json!({}), &mut session, &ui)
        .unwrap();
    assert_consistent(&session);
    assert_eq!(
        registry
            .get("doc.commit_body")
            .unwrap()
            .unavailable_reason(&session),
        None
    );
    registry
        .call("doc.cancel_body", json!({}), &mut session, &ui)
        .unwrap();

    // One body, unselected then selected
    registry
        .call("doc.create_body", json!({}), &mut session, &ui)
        .unwrap();
    assert_consistent(&session);
    assert_eq!(
        registry
            .get("doc.undo")
            .unwrap()
            .unavailable_reason(&session),
        None
    );
    assert_eq!(
        registry
            .get("doc.shell")
            .unwrap()
            .unavailable_reason(&session),
        None
    );
    registry
        .call(
            "select.entity",
            json!({ "entity": "f1" }),
            &mut session,
            &ui,
        )
        .unwrap();
    assert_consistent(&session);
    assert_eq!(
        registry
            .get("doc.delete_feature")
            .unwrap()
            .unavailable_reason(&session),
        None
    );
    assert_eq!(
        registry
            .get("doc.delete_features")
            .unwrap()
            .unavailable_reason(&session),
        None
    );

    // Two bodies, both selected
    registry
        .call("doc.create_body", json!({}), &mut session, &ui)
        .unwrap();
    registry
        .call(
            "select.entity",
            json!({ "entity": "f1" }),
            &mut session,
            &ui,
        )
        .unwrap();
    registry
        .call(
            "select.entity",
            json!({ "entity": "f2", "additive": true }),
            &mut session,
            &ui,
        )
        .unwrap();
    assert_consistent(&session);
    assert_eq!(
        registry
            .get("doc.delete_feature")
            .unwrap()
            .unavailable_reason(&session),
        Some("select a single body")
    );
    assert_eq!(
        registry
            .get("doc.delete_features")
            .unwrap()
            .unavailable_reason(&session),
        None
    );

    // After undo: redo becomes available
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .unwrap();
    assert_consistent(&session);
    assert_eq!(
        registry
            .get("doc.redo")
            .unwrap()
            .unavailable_reason(&session),
        None
    );

    // Selection array inspection and ribbon/task metadata checks
    assert!(
        registry
            .get("doc.delete_features")
            .unwrap()
            .selection_is_array()
    );
    assert!(
        !registry
            .get("doc.delete_feature")
            .unwrap()
            .selection_is_array()
    );
    assert!(
        !registry
            .get("doc.create_body")
            .unwrap()
            .selection_is_array()
    );

    assert!(registry.get("ui.toggle_diff").unwrap().on_tile);
    for id in [
        "view.orbit",
        "view.pan",
        "view.zoom",
        "system.press",
        "doc.set_feature",
        "doc.preview_body_size",
        "doc.rollback",
        cadio_model::commands::CREATE_PROFILE,
        "doc.combine",
        "ui.task",
        "ui.task_param",
        "ui.task_commit",
        "ui.task_cancel",
    ] {
        assert!(
            !registry.get(id).unwrap().on_tile,
            "`{id}` must be off_tile"
        );
    }

    for id in [
        "ui.task",
        "ui.task_param",
        "ui.task_commit",
        "ui.task_cancel",
    ] {
        let cmd = registry.get(id).unwrap();
        assert_eq!(cmd.group, Group::System);
        assert_eq!(
            cmd.result_schema()
                .get("additionalProperties")
                .and_then(|v| v.as_bool()),
            Some(false),
            "`{id}` result schema must be closed"
        );
    }

    let before = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.features().len(),
        session.pending().is_some(),
    );
    let opened = registry
        .call(
            "ui.task",
            json!({ "command": "doc.shell" }),
            &mut session,
            &ui,
        )
        .unwrap();
    assert_eq!(
        opened.result,
        json!({ "open": true, "command": "doc.shell" })
    );
    let missing = registry
        .call(
            "ui.task",
            json!({ "command": "doc.does_not_exist" }),
            &mut session,
            &ui,
        )
        .unwrap_err();
    assert!(matches!(missing, CommandError::UnknownCommand(_)));
    let param = registry
        .call(
            "ui.task_param",
            json!({ "key": "wall", "value": 3.0 }),
            &mut session,
            &ui,
        )
        .unwrap();
    assert_eq!(param.result, json!({ "open": true }));
    let committed = registry
        .call("ui.task_commit", json!({}), &mut session, &ui)
        .unwrap();
    assert_eq!(committed.result, json!({ "open": false }));
    let cancelled = registry
        .call("ui.task_cancel", json!({}), &mut session, &ui)
        .unwrap();
    assert_eq!(cancelled.result, json!({ "open": false }));
    let after = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.features().len(),
        session.pending().is_some(),
    );
    assert_eq!(before, after, "ui.task* must not mutate session state");
}

#[test]
fn doc_set_hidden_toggles_visibility_forgets_selection_and_undoes() {
    use super::Group;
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
    use super::Group;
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
    use super::Group;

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
    use super::Group;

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
    use super::Group;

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

#[test]
fn wave9_material_presets_rotate_gizmo_mode_and_gizmo_set() {
    use super::Group;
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
    use super::Group;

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

#[test]
fn wave11_command_schemas_off_tile_and_scoped_commands_invariant() {
    use super::Group;

    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session.view_mut().set_viewport(800.0, 600.0);

    let wave11_ids = [
        "ui.source_hover",
        "ui.source_scrub",
        "ui.source_scrub_cancel",
        "ui.patch_accept",
        "ui.patch_reject",
        "ui.agent_filter",
        "ui.agent_locate",
        "ui.agent_undo",
        "ui.dismiss_refusal",
        "ui.refusal_recover",
    ];
    for id in wave11_ids {
        let cmd = registry
            .get(id)
            .unwrap_or_else(|| panic!("Wave 11 command `{id}` missing"));
        assert!(!cmd.on_tile, "`{id}` must be off_tile");
        assert!(!cmd.records, "`{id}` must not record");
        assert_eq!(cmd.group, Group::System, "group mismatch for `{id}`");
        let params_schema = cmd.params_schema();
        assert_eq!(
            params_schema
                .get("additionalProperties")
                .and_then(|v| v.as_bool()),
            Some(false),
            "`{id}` params schema must be closed: {params_schema}"
        );
        assert!(
            crate::agent::policy::path_properties(&params_schema).is_empty(),
            "`{id}` must declare zero file-path schema fields: {params_schema}"
        );
        assert_eq!(
            cmd.result_schema()
                .get("additionalProperties")
                .and_then(|v| v.as_bool()),
            Some(false),
            "`{id}` result schema must be closed"
        );
    }

    // Preserve `the_scoped_commands_are_the_reviewed_ones`: zero new path-taking commands.
    let reviewed: std::collections::BTreeSet<String> = [
        "doc.save",
        "doc.open",
        "doc.recover",
        "doc.compare",
        "doc.patch",
        "doc.apply_patch",
        "doc.export_stl",
        "doc.export_step",
        "doc.export_3mf",
        "doc.export_drawing_sheet",
        "doc.export_dxf",
        "doc.export_svg",
        "doc.export_pdf",
        "doc.export_gltf",
        "doc.import_step",
        "doc.import_assembly",
        "doc.import_subassembly",
        "doc.import_dxf",
        "doc.import_svg",
        "design.open",
        "design.add",
        "design.append",
        "design.edit",
        "design.rename",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(crate::agent::policy::scoped_commands(&registry), reviewed);

    // Check enum schemas for ui.agent_filter and ui.refusal_recover.
    let recover_schema = registry.get("ui.refusal_recover").unwrap().params_schema();
    assert!(
        recover_schema.to_string().contains("reduce_50")
            && recover_schema.to_string().contains("locate"),
        "unexpected ui.refusal_recover schema: {recover_schema}"
    );

    // Build two bodies + a hidden body + a suppressed body + a non-geometry doc.fit feature.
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
    let fit_id = registry
        .call(
            "doc.fit",
            json!({ "a": f1, "b": f2, "declared": 0.0 }),
            &mut session,
            &ui,
        )
        .expect("fit")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    registry
        .call(
            "doc.place",
            json!({ "id": f1, "x": 50.0 }),
            &mut session,
            &ui,
        )
        .expect("move f1");
    registry
        .call(
            "doc.set_hidden",
            json!({ "id": f2, "hidden": true }),
            &mut session,
            &ui,
        )
        .expect("hide f2");
    registry
        .call(
            "doc.set_suppressed",
            json!({ "id": f3, "suppressed": true }),
            &mut session,
            &ui,
        )
        .expect("suppress f3");

    let doc_before = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );

    // 1. Non-mutating UI commands validate and leave Session state unchanged.
    assert_eq!(
        registry
            .call("ui.source_hover", json!({ "line": 4 }), &mut session, &ui)
            .expect("hover line 4")
            .result,
        json!({ "line": 4, "entities": [] })
    );
    assert_eq!(
        registry
            .call("ui.source_hover", json!({}), &mut session, &ui)
            .expect("clear hover")
            .result,
        json!({ "line": null, "entities": [] })
    );
    assert!(matches!(
        registry
            .call("ui.source_hover", json!({ "line": 0 }), &mut session, &ui)
            .unwrap_err(),
        CommandError::InvalidParams(_)
    ));
    assert!(matches!(
        registry
            .call(
                "ui.source_hover",
                json!({ "line": 1, "extra": 1 }),
                &mut session,
                &ui,
            )
            .unwrap_err(),
        CommandError::UnknownParameter { .. }
    ));

    let scrub_preview = registry
        .call(
            "ui.source_scrub",
            json!({ "line": 2, "nth": 0, "value": 25.0, "commit": false }),
            &mut session,
            &ui,
        )
        .expect("scrub preview");
    assert_eq!(
        scrub_preview.result,
        json!({ "active": true, "line": 2, "nth": 0, "value": 25.0, "committed": false })
    );
    assert!(
        registry
            .call(
                "ui.source_scrub",
                json!({ "commit": true }),
                &mut session,
                &ui,
            )
            .is_ok()
    );
    for (bad_scrub, expect_invalid) in [
        (json!({}), false),
        (json!({ "line": 0, "value": 10.0 }), true),
        (json!({ "line": 2, "value": "nan" }), true),
    ] {
        let err = registry
            .call("ui.source_scrub", bad_scrub, &mut session, &ui)
            .unwrap_err();
        if expect_invalid {
            assert!(matches!(err, CommandError::InvalidParams(_)), "{err:?}");
        } else {
            assert!(matches!(err, CommandError::Refused(_)), "{err:?}");
        }
    }

    assert_eq!(
        registry
            .call("ui.source_scrub_cancel", json!({}), &mut session, &ui)
            .unwrap()
            .result,
        json!({ "cancelled": false })
    );
    assert_eq!(
        registry
            .call("ui.patch_accept", json!({}), &mut session, &ui)
            .unwrap()
            .result["applied"],
        json!(false)
    );
    assert_eq!(
        registry
            .call("ui.patch_reject", json!({}), &mut session, &ui)
            .unwrap()
            .result,
        json!({ "rejected": false })
    );
    assert_eq!(
        registry
            .call("ui.dismiss_refusal", json!({}), &mut session, &ui)
            .unwrap()
            .result,
        json!({ "dismissed": false })
    );

    for filter in ["all", "mutations", "refused"] {
        assert_eq!(
            registry
                .call(
                    "ui.agent_filter",
                    json!({ "filter": filter }),
                    &mut session,
                    &ui,
                )
                .unwrap()
                .result,
            json!({ "filter": filter })
        );
    }
    assert!(matches!(
        registry
            .call(
                "ui.agent_filter",
                json!({ "filter": "errors" }),
                &mut session,
                &ui,
            )
            .unwrap_err(),
        CommandError::InvalidParams(_)
    ));

    for action in ["reduce_50", "locate"] {
        assert_eq!(
            registry
                .call(
                    "ui.refusal_recover",
                    json!({ "action": action }),
                    &mut session,
                    &ui,
                )
                .unwrap()
                .result,
            json!({ "action": action, "applied": false })
        );
    }
    assert!(matches!(
        registry
            .call(
                "ui.refusal_recover",
                json!({ "action": "delete" }),
                &mut session,
                &ui,
            )
            .unwrap_err(),
        CommandError::InvalidParams(_)
    ));

    // 2. ui.agent_locate selects & frames visible target without mutating document,
    //    and refuses missing / hidden / suppressed / rolled-back / non-geometry targets.
    let located = registry
        .call(
            "ui.agent_locate",
            json!({ "target": f1 }),
            &mut session,
            &ui,
        )
        .expect("locate visible f1");
    assert_eq!(located.result, json!({ "target": f1, "selected": true }));
    assert_eq!(session.selected_feature_ids(), vec![f1.clone()]);
    assert!((session.view().camera().target().x - 50.0).abs() < 1e-3);

    assert!(matches!(
        registry
            .call(
                "ui.agent_locate",
                json!({ "target": "   " }),
                &mut session,
                &ui
            )
            .unwrap_err(),
        CommandError::InvalidParams(_)
    ));
    for bad_target in ["missing", f2.as_str(), f3.as_str(), fit_id.as_str()] {
        let err = registry
            .call(
                "ui.agent_locate",
                json!({ "target": bad_target }),
                &mut session,
                &ui,
            )
            .unwrap_err();
        assert!(
            matches!(err, CommandError::Refused(_)),
            "expected Refused for `{bad_target}`, got {err:?}"
        );
    }
    assert_eq!(
        session.selected_feature_ids(),
        vec![f1.clone()],
        "failed locate must preserve existing selection"
    );

    let doc_after = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );
    assert_eq!(
        doc_before, doc_after,
        "Wave 11 hover/scrub/patch/filter/locate/refusal commands must not mutate document"
    );
}

#[test]
fn wave11_patch_review_deltas_single_step_undo_and_load_text_undo() {
    let registry = registry(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let dir = std::env::temp_dir().join(format!("cadio-wave11-patch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");

    // 1. Base document with two boxes: f1 (10x10x10, vol=1000) and f2 (5x5x4, vol=100).
    let mut session = Session::new();
    let f1 = registry
        .call(
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "below": 2.0, "above": 8.0 }),
            &mut session,
            &ui,
        )
        .expect("f1")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let _f2 = registry
        .call(
            "doc.create_body",
            json!({ "width": 5.0, "height": 5.0, "below": 2.0, "above": 2.0 }),
            &mut session,
            &ui,
        )
        .expect("f2")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let base_path = dir.join("base.cadio");
    registry
        .call(
            "doc.save",
            json!({ "path": base_path.to_string_lossy() }),
            &mut session,
            &ui,
        )
        .expect("save base");

    let base_doc = crate::session::program::save(&session);
    let base_text = base_doc.to_text();
    let base_digest = base_doc.digest().to_string();
    let base_rev = session.revision();
    let base_undo = session.undo_depth();

    // 2. Build a drift-free patched program file from base: modify f1 width (10 -> 20, vol 2000),
    //    delete f2, and add a cylinder f3 (radius=2, height=10, 3 faces, 3 edges).
    let mut patched = Session::new();
    registry
        .call(
            "doc.load_text",
            json!({ "text": base_text.replace("\"width\":10.0", "\"width\":20.0") }),
            &mut patched,
            &ui,
        )
        .expect("load modified base");
    registry
        .call(
            "doc.delete_feature",
            json!({ "id": _f2 }),
            &mut patched,
            &ui,
        )
        .expect("delete f2");
    registry
        .call(
            "doc.create_cylinder",
            json!({ "radius": 2.0, "height": 10.0 }),
            &mut patched,
            &ui,
        )
        .expect("add cyl f3");
    let patched_doc = crate::session::program::save(&patched);
    let patched_text = patched_doc.to_text();
    let patch_path = dir.join("patched.cadio");
    std::fs::write(&patch_path, &patched_text).expect("write patch");

    // 3. doc.patch returns enriched geometric deltas + base metadata without mutating session.
    let review = registry
        .call(
            "doc.patch",
            json!({ "path": patch_path.to_string_lossy() }),
            &mut session,
            &ui,
        )
        .expect("doc.patch")
        .result;
    assert_eq!(review["drift"], json!([]));
    assert_eq!(session.revision(), base_rev, "doc.patch must not mutate");
    assert_eq!(session.undo_depth(), base_undo);
    assert_eq!(review["base_digest"], json!(base_digest));
    assert_eq!(review["base_revision"], json!(base_rev));
    assert_eq!(review["unit"], json!("mm"));
    let expected_cyl_vol = std::f64::consts::PI * 4.0 * 10.0;
    let vol_before = review["volume_before"].as_f64().unwrap();
    let vol_after = review["volume_after"].as_f64().unwrap();
    let vol_delta = review["volume_delta"].as_f64().unwrap();
    assert!((vol_before - 1100.0).abs() < 1e-6, "before={vol_before}");
    assert!(
        (vol_after - (2000.0 + expected_cyl_vol)).abs() < 1.0,
        "after={vol_after}"
    );
    assert!((vol_delta - (vol_after - vol_before)).abs() < 1e-9);
    assert_eq!(review["faces_before"], json!(12));
    assert_eq!(review["faces_after"], json!(9));
    assert_eq!(review["faces_delta"], json!(-3));
    assert_eq!(review["edges_before"], json!(24));
    assert_eq!(review["edges_after"], json!(15));
    assert_eq!(review["edges_delta"], json!(-9));

    // 4. doc.apply_patch applies in ONE undoable step, preserving dirty=false & path,
    //    and doc.undo restores BOTH geometry AND Document Program text!
    let applied = registry
        .call(
            "doc.apply_patch",
            json!({ "path": patch_path.to_string_lossy() }),
            &mut session,
            &ui,
        )
        .expect("doc.apply_patch")
        .result;
    assert_eq!(applied["dirty"], json!(false));
    assert!(!session.is_dirty(), "replace_with_patch sets dirty=false");
    assert_eq!(
        session.path(),
        Some(patch_path.to_string_lossy().as_ref()),
        "replace_with_patch updates session path"
    );
    assert_eq!(session.undo_depth(), base_undo + 1);
    assert_eq!(
        crate::session::program::save(&session).to_text(),
        patched_text
    );

    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo patch");
    assert_eq!(session.features().len(), 2);
    assert_eq!(session.computed_features().len(), 2);
    assert_eq!(session.features()[0].id, f1);
    let restored_vol: f64 = session.features().iter().filter_map(|f| f.volume()).sum();
    assert!((restored_vol - 1100.0).abs() < 1e-6, "{restored_vol}");
    assert_eq!(
        crate::session::program::save(&session).to_text(),
        base_text,
        "doc.undo after doc.apply_patch must restore Document Program text too"
    );

    registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .expect("redo patch");
    assert_eq!(
        crate::session::program::save(&session).to_text(),
        patched_text
    );

    // 5. doc.load_text records ONE undoable step restoring both geometry and program text.
    let before_load_text = crate::session::program::save(&session).to_text();
    let undo_before_load = session.undo_depth();
    let edited_text = before_load_text.replace("\"width\":20.0", "\"width\":30.0");
    registry
        .call(
            "doc.load_text",
            json!({ "text": edited_text }),
            &mut session,
            &ui,
        )
        .expect("doc.load_text");
    assert_eq!(session.undo_depth(), undo_before_load + 1);
    assert_eq!(
        crate::session::program::save(&session).to_text(),
        edited_text
    );
    let vol_edited = session.features()[0].volume().unwrap();
    assert!((vol_edited - 3000.0).abs() < 1e-6, "{vol_edited}");

    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo load_text");
    assert_eq!(
        crate::session::program::save(&session).to_text(),
        before_load_text
    );
    let vol_undone = session.features()[0].volume().unwrap();
    assert!((vol_undone - 2000.0).abs() < 1e-6, "{vol_undone}");

    // 6. Negative controls: invalid doc.load_text leaves session untouched; dirty doc.apply_patch
    //    refuses without discard and succeeds with discard: true while resetting dirty=false.
    let before_bad = (
        session.revision(),
        session.undo_depth(),
        session.features().to_vec(),
        crate::session::program::save(&session).to_text(),
    );
    let bad_load = registry
        .call(
            "doc.load_text",
            json!({ "text": before_bad.3.replace("doc.create_body", "doc.unknown_cmd") }),
            &mut session,
            &ui,
        )
        .unwrap_err();
    assert!(matches!(bad_load, CommandError::Refused(_)));
    assert_eq!(
        (
            session.revision(),
            session.undo_depth(),
            session.features().to_vec(),
            crate::session::program::save(&session).to_text(),
        ),
        before_bad
    );
    assert!(session.is_dirty(), "doc.undo left session dirty");
    let dirty_refused = registry
        .call(
            "doc.apply_patch",
            json!({ "path": patch_path.to_string_lossy() }),
            &mut session,
            &ui,
        )
        .unwrap_err();
    assert!(
        matches!(dirty_refused, CommandError::Refused(ref msg) if msg.contains("unsaved changes"))
    );
    let applied_discard = registry
        .call(
            "doc.apply_patch",
            json!({ "path": patch_path.to_string_lossy(), "discard": true }),
            &mut session,
            &ui,
        )
        .expect("doc.apply_patch with discard");
    assert_eq!(applied_discard.result["dirty"], json!(false));
    assert!(!session.is_dirty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wave11_agent_entry_enrichment_and_guarded_agent_undo() {
    use crate::agent::{Host, Request};

    let registry = registry(ParamCheck::Strict);
    let mut host = Host::new();

    // 1. Read-only call: sequence=1, mutated=false, no target/created/message.
    let obs = host.call(Request {
        id: "observe.document".to_owned(),
        params: json!({}),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(obs.ok);

    // 2. Body creation via doc.create_body: target=None, created=Some("f1"), locate_target=Some("f1").
    let create_box = host.call(Request {
        id: "doc.create_body".to_owned(),
        params: json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(create_box.ok);

    // 3. Body creation via doc.fixture_add_body: created[0] fallback -> created=Some("f2").
    let create_fix = host.call(Request {
        id: "doc.fixture_add_body".to_owned(),
        params: json!({}),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(create_fix.ok);

    // 4. Parametric edit with explicit id: target=Some("f1"), created=None.
    let cut_ok = host.call(Request {
        id: "doc.cut_hole".to_owned(),
        params: json!({ "id": "f1", "radius": 2.0 }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(cut_ok.ok);

    // 5. Refusal captures exact message and mutated=false.
    let cut_refused = host.call(Request {
        id: "doc.cut_hole".to_owned(),
        params: json!({ "id": "f1", "radius": 999.0 }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(!cut_refused.ok);

    // 6. Unknown command captures exact message and kind.
    let unknown = host.call(Request {
        id: "doc.does_not_exist".to_owned(),
        params: json!({}),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(!unknown.ok);

    let journal = host.core().journal();
    assert_eq!(journal.len(), 6);
    // Newest first: sequences 6, 5, 4, 3, 2, 1.
    let e_unknown = &journal[0];
    let e_refused = &journal[1];
    let e_cut = &journal[2];
    let e_fix = &journal[3];
    let e_box = &journal[4];
    let e_obs = &journal[5];

    assert_eq!(e_obs.sequence, 1);
    assert!(e_obs.ok && !e_obs.mutated);
    assert_eq!(e_obs.target, None);
    assert_eq!(e_obs.created, None);
    assert_eq!(e_obs.locate_target(), None);
    assert_eq!(e_obs.message, None);

    assert_eq!(e_box.sequence, 2);
    assert!(e_box.ok && e_box.mutated);
    assert_eq!(e_box.target, None);
    assert_eq!(e_box.created.as_deref(), Some("f1"));
    assert_eq!(e_box.locate_target(), Some("f1"));

    assert_eq!(e_fix.sequence, 3);
    assert!(e_fix.ok && e_fix.mutated);
    assert_eq!(e_fix.target, None);
    assert_eq!(e_fix.created.as_deref(), Some("f2"));
    assert_eq!(e_fix.locate_target(), Some("f2"));

    assert_eq!(e_cut.sequence, 4);
    assert!(e_cut.ok && e_cut.mutated);
    assert_eq!(e_cut.target.as_deref(), Some("f1"));
    assert_eq!(e_cut.created, None);
    assert_eq!(e_cut.locate_target(), Some("f1"));

    assert_eq!(e_refused.sequence, 5);
    assert!(!e_refused.ok && !e_refused.mutated);
    assert_eq!(e_refused.kind.as_deref(), Some("refused"));
    assert!(e_refused.message.as_ref().is_some_and(|m| !m.is_empty()));
    assert_eq!(e_refused.target.as_deref(), Some("f1"));

    assert_eq!(e_unknown.sequence, 6);
    assert!(!e_unknown.ok && !e_unknown.mutated);
    assert_eq!(e_unknown.kind.as_deref(), Some("unknown_command"));
    assert!(
        e_unknown
            .message
            .as_deref()
            .is_some_and(|m| m.contains("doc.does_not_exist"))
    );

    // Guarded ui.agent_undo checks against the populated agent journal snapshot.
    let agent_snapshot = host.state().lock().unwrap().clone();
    let ui_with_journal = UiSnapshot {
        agent: agent_snapshot,
        ..Default::default()
    };

    // Refuses non-mutating, refused, superseded, missing, and sequence=0.
    for bad_seq in [1_u64, 3, 5, 6, 99] {
        let err = registry
            .call(
                "ui.agent_undo",
                json!({ "sequence": bad_seq }),
                host.session_mut(),
                &ui_with_journal,
            )
            .unwrap_err();
        assert!(
            matches!(err, CommandError::Refused(_)),
            "sequence={bad_seq} must refuse: {err:?}"
        );
    }
    assert!(matches!(
        registry
            .call(
                "ui.agent_undo",
                json!({ "sequence": 0 }),
                host.session_mut(),
                &ui_with_journal,
            )
            .unwrap_err(),
        CommandError::InvalidParams(_)
    ));

    // Latest reversible mutation (sequence 4: rev 2 -> 3) succeeds.
    assert_eq!(host.session().revision(), 3);
    let undone = registry
        .call(
            "ui.agent_undo",
            json!({ "sequence": 4 }),
            host.session_mut(),
            &ui_with_journal,
        )
        .expect("undo latest agent mutation");
    assert_eq!(
        undone.result,
        json!({ "sequence": 4, "command": "doc.cut_hole", "undone": true, "revision": 4 })
    );

    // Repeating ui.agent_undo on sequence 4 now refuses cleanly because revision moved to 4.
    let double_undo = registry
        .call(
            "ui.agent_undo",
            json!({ "sequence": 4 }),
            host.session_mut(),
            &ui_with_journal,
        )
        .unwrap_err();
    assert!(
        matches!(double_undo, CommandError::Refused(ref msg) if msg.contains("only the latest un-superseded mutation")),
        "unexpected error: {double_undo:?}"
    );
    assert_eq!(host.session().revision(), 4);

    // Out-of-order guard: agent applies mutation A (seq=7, rev 4 -> 5), then human edit B
    // moves revision to 6; undoing A must refuse cleanly without undoing B.
    let agent_a = host.call(Request {
        id: "doc.create_body".to_owned(),
        params: json!({ "width": 8.0, "height": 8.0, "below": 2.0, "above": 2.0 }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(agent_a.ok);
    let seq_a = host.core().journal()[0].sequence;
    assert_eq!(host.session().revision(), 5);

    // Human edit B directly on session moves revision to 6.
    registry
        .call(
            "doc.create_body",
            json!({ "width": 6.0, "height": 6.0, "below": 1.0, "above": 1.0 }),
            host.session_mut(),
            &UiSnapshot::default(),
        )
        .expect("human edit B");
    assert_eq!(host.session().revision(), 6);
    let features_before_guard = host.session().features().len();

    let ui_after_a = UiSnapshot {
        agent: host.state().lock().unwrap().clone(),
        ..Default::default()
    };
    let superseded = registry
        .call(
            "ui.agent_undo",
            json!({ "sequence": seq_a }),
            host.session_mut(),
            &ui_after_a,
        )
        .unwrap_err();
    assert!(
        matches!(superseded, CommandError::Refused(ref msg) if msg.contains("from rev 5 at current rev 6")),
        "unexpected error: {superseded:?}"
    );
    assert_eq!(host.session().revision(), 6);
    assert_eq!(host.session().features().len(), features_before_guard);
}

#[test]
fn wave12_async_rebuild_commands_schemas_off_tile_and_scoped_commands_invariant() {
    use super::Group;

    let registry = registry(ParamCheck::Strict);
    let mut session = Session::new();
    let ui = UiSnapshot::default();

    for id in ["ui.rebuild_async", "ui.rebuild_cancel"] {
        let cmd = registry
            .get(id)
            .unwrap_or_else(|| panic!("Wave 12 command `{id}` missing"));
        assert!(!cmd.on_tile, "`{id}` must be off_tile");
        assert!(!cmd.records, "`{id}` must not record");
        assert_eq!(cmd.group, Group::System, "group mismatch for `{id}`");
        let params_schema = cmd.params_schema();
        assert_eq!(
            params_schema
                .get("additionalProperties")
                .and_then(|v| v.as_bool()),
            Some(false),
            "`{id}` params schema must be closed: {params_schema}"
        );
        assert!(
            crate::agent::policy::path_properties(&params_schema).is_empty(),
            "`{id}` must declare zero file-path schema fields: {params_schema}"
        );
        assert_eq!(
            cmd.result_schema()
                .get("additionalProperties")
                .and_then(|v| v.as_bool()),
            Some(false),
            "`{id}` result schema must be closed"
        );
    }

    let reviewed: std::collections::BTreeSet<String> = [
        "doc.save",
        "doc.open",
        "doc.recover",
        "doc.compare",
        "doc.patch",
        "doc.apply_patch",
        "doc.export_stl",
        "doc.export_step",
        "doc.export_3mf",
        "doc.export_drawing_sheet",
        "doc.export_dxf",
        "doc.export_svg",
        "doc.export_pdf",
        "doc.export_gltf",
        "doc.import_step",
        "doc.import_assembly",
        "doc.import_subassembly",
        "doc.import_dxf",
        "doc.import_svg",
        "design.open",
        "design.add",
        "design.append",
        "design.edit",
        "design.rename",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(crate::agent::policy::scoped_commands(&registry), reviewed);

    let before = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );

    let rebuild_ok = registry
        .call(
            "ui.rebuild_async",
            json!({ "delay_ms": 99_999 }),
            &mut session,
            &ui,
        )
        .expect("ui.rebuild_async");
    assert_eq!(
        rebuild_ok.result,
        json!({ "accepted": true, "generation": 0, "total": 0, "delay_ms": 5000 })
    );

    for bad in [
        json!({ "text": "   \t\n" }),
        json!({ "text": "not valid cadio" }),
        json!({ "text": "# cadio-document 2\n! id d\n! name t\n! units mm\n+ h1 doc.unknown_cmd {}\n" }),
        json!({ "unknown": true }),
    ] {
        assert!(
            registry
                .call("ui.rebuild_async", bad.clone(), &mut session, &ui)
                .is_err(),
            "negative control should refuse: {bad}"
        );
    }

    let cancel_idle = registry
        .call("ui.rebuild_cancel", json!({}), &mut session, &ui)
        .expect("idle ui.rebuild_cancel");
    assert_eq!(
        cancel_idle.result,
        json!({ "cancelled": false, "generation": null })
    );
    assert!(
        registry
            .call(
                "ui.rebuild_cancel",
                json!({ "extra": 1 }),
                &mut session,
                &ui
            )
            .is_err()
    );

    let observe_none = registry
        .call("observe.ui", json!({}), &mut session, &ui)
        .expect("observe.ui null rebuild");
    assert_eq!(observe_none.result["rebuild"], json!(null));

    let after = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );
    assert_eq!(
        before, after,
        "headless ui.rebuild_* must not mutate session"
    );
}

#[test]
fn wave13_set_constraints_schema_off_tile_selection_and_scoped_commands_invariant() {
    use super::Group;

    let registry = registry(ParamCheck::Strict);
    let mut session = Session::new();
    let ui = UiSnapshot::default();

    let cmd = registry
        .get("doc.set_constraints")
        .expect("doc.set_constraints registered");
    assert!(cmd.records, "`doc.set_constraints` must be recorded");
    assert_eq!(cmd.selection_param, Some("id"));
    assert!(!cmd.on_tile, "`doc.set_constraints` must be off_tile");
    assert_eq!(cmd.group, Group::Modify);

    let params_schema = cmd.params_schema();
    assert_eq!(
        params_schema
            .get("additionalProperties")
            .and_then(|v| v.as_bool()),
        Some(false),
        "`doc.set_constraints` params schema must be closed: {params_schema}"
    );
    assert!(
        crate::agent::policy::path_properties(&params_schema).is_empty(),
        "`doc.set_constraints` must declare zero file-path schema fields: {params_schema}"
    );
    assert!(cmd.result_schema().is_object());

    let reviewed: std::collections::BTreeSet<String> = [
        "doc.save",
        "doc.open",
        "doc.recover",
        "doc.compare",
        "doc.patch",
        "doc.apply_patch",
        "doc.export_stl",
        "doc.export_step",
        "doc.export_3mf",
        "doc.export_drawing_sheet",
        "doc.export_dxf",
        "doc.export_svg",
        "doc.export_pdf",
        "doc.export_gltf",
        "doc.import_step",
        "doc.import_assembly",
        "doc.import_subassembly",
        "doc.import_dxf",
        "doc.import_svg",
        "design.open",
        "design.add",
        "design.append",
        "design.edit",
        "design.rename",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(crate::agent::policy::scoped_commands(&registry), reviewed);

    registry
        .call(
            cadio_model::commands::CREATE_PROFILE,
            json!({
                "plane": "xy",
                "points": [[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0]],
                "below": 2.0,
                "above": 2.0,
            }),
            &mut session,
            &ui,
        )
        .expect("profile f1");

    let before = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );

    let unknown_param = registry
        .call(
            "doc.set_constraints",
            json!({ "id": "f1", "constraints": [], "extra": true }),
            &mut session,
            &ui,
        )
        .expect_err("unknown param refused");
    assert!(matches!(
        unknown_param,
        CommandError::UnknownParameter { .. }
    ));

    for bad in [
        json!({ "id": "f1" }),
        json!({ "id": "f1", "constraints": [{ "kind": "unknown_kind", "segment": 0 }] }),
        json!({ "id": "f1", "constraints": [{ "kind": "horizontal", "segment": 0, "bogus": 1 }] }),
    ] {
        let err = registry
            .call("doc.set_constraints", bad.clone(), &mut session, &ui)
            .expect_err("invalid schema payload refused");
        assert!(
            matches!(err, CommandError::InvalidParams(_)),
            "expected InvalidParams for {bad}, got {err:?}"
        );
    }

    let after = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.features().to_vec(),
    );
    assert_eq!(
        before, after,
        "negative controls must leave session untouched"
    );
}
