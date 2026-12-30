mod ui_and_waves_4_to_8;
mod waves_11_to_13;
mod waves_9_to_10;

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

fn reviewed_scoped_commands() -> std::collections::BTreeSet<String> {
    [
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
        "doc.export_flat_pattern_dxf",
        "doc.export_gcode",
        "doc.export_svg",
        "doc.export_pdf",
        "doc.export_gltf",
        "doc.import_step",
        "doc.import_assembly",
        "doc.import_subassembly",
        "doc.import_dxf",
        "doc.import_svg",
        "doc.import_drawing",
        "doc.register_custom_feature",
        "design.open",
        "design.add",
        "design.append",
        "design.edit",
        "design.rename",
        "observe.review_sheet",
        "view.material",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}
