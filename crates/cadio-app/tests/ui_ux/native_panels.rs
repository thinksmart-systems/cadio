use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

#[test]
fn isolate_dock_and_context_controls_share_the_active_document() {
    let mut w = Workbench::new();
    w.call("doc.create_body", json!({})).unwrap();
    w.call("doc.create_cylinder", json!({})).unwrap();
    let before = w.session().revision();
    assert_eq!(
        w.call("ui.isolate", json!({"id":"f1"})).unwrap().result["isolated"],
        "f1"
    );
    assert_eq!(w.session().scene().iter().filter(|e| e.visible).count(), 1);
    w.call("ui.unisolate", json!({})).unwrap();
    assert_eq!(w.session().scene().iter().filter(|e| e.visible).count(), 2);
    assert_eq!(w.session().revision(), before);
    assert_eq!(
        w.call("ui.tab", json!({"tab":"view"})).unwrap().result["tab"],
        "View"
    );
    assert_eq!(
        w.call("ui.right_dock_split", json!({})).unwrap().result["split"],
        true
    );
    assert_eq!(
        w.call("ui.right_dock_split", json!({})).unwrap().result["split"],
        false
    );
    assert_eq!(
        w.call("ui.provenance_toggle", json!({})).unwrap().result["collapsed"],
        false
    );
    assert_eq!(
        w.call("ui.metrics_toggle", json!({})).unwrap().result["collapsed"],
        true
    );
    assert_eq!(
        w.call("ui.tree_menu", json!({"id":"f2"})).unwrap().result["id"],
        "f2"
    );
    assert!(w.call("ui.tree_menu", json!({"id":"missing"})).is_err());
}

#[test]
fn refusal_locates_the_actual_body_and_retries_the_same_command() {
    let mut w = Workbench::new();
    w.call(
        "doc.create_body",
        json!({"id":"f1","width":20.,"height":20.,"above":5.,"below":5.}),
    )
    .unwrap();
    let rev = w.session().revision();
    w.call("doc.fillet", json!({"id":"f1","radius":12.}))
        .unwrap_err();
    w.call("observe.state", json!({})).ok();
    assert_eq!(
        w.call("ui.refusal_recover", json!({"action":"locate"}))
            .unwrap()
            .result["applied"],
        true
    );
    assert_eq!(w.session().selected_feature_id(), Some("f1"));
    assert_eq!(w.session().revision(), rev);
    assert_eq!(
        w.call("ui.refusal_recover", json!({"action":"reduce_50"}))
            .unwrap()
            .result["applied"],
        true
    );
    assert!(w.session().revision() > rev);
    assert_eq!(
        w.call("ui.dismiss_refusal", json!({})).unwrap().result["dismissed"],
        false
    );
}

#[test]
fn a_prefilled_task_needs_a_body_but_does_not_need_a_viewport_pick() {
    let mut w = Workbench::new();
    let chamfer = json!({"command":"doc.chamfer","params":{"id":"f1","edges":[0],"distance":1.}});
    assert!(
        w.call("ui.task", chamfer.clone())
            .unwrap_err()
            .to_string()
            .contains("add a body first")
    );
    w.call("doc.create_body", json!({})).unwrap();
    w.call("select.clear", json!({})).unwrap();
    for id in [json!(null), json!(""), json!(["f1"])] {
        assert!(
            w.call(
                "ui.task",
                json!({"command":"doc.chamfer","params":{"id":id}})
            )
            .unwrap_err()
            .to_string()
            .contains("select one body")
        );
    }
    let undo = w.session().undo_depth();
    w.call("ui.task", chamfer).unwrap();
    assert!(w.task_preview_scene().is_some());
    w.call("ui.task_commit", json!({})).unwrap();
    assert_eq!(w.session().undo_depth(), undo + 1);

    w.call("select.clear", json!({})).unwrap();
    assert!(
        w.call(
            "ui.task",
            json!({"command":"doc.delete_features","params":{"ids":[]}})
        )
        .unwrap_err()
        .to_string()
        .contains("select at least one body")
    );
    w.call(
        "ui.task",
        json!({"command":"doc.delete_features","params":{"ids":["f1"]}}),
    )
    .unwrap();
    w.call("ui.task_commit", json!({})).unwrap();
    assert!(w.session().features().is_empty());
}

#[test]
fn a_prefilled_task_target_does_not_inherit_edges_from_another_body() {
    use cadio_viewer::{EntityId, Pick, PickKind};

    let mut w = Workbench::new();
    w.call("doc.create_body", json!({})).unwrap();
    w.call("doc.create_body", json!({})).unwrap();
    let body = w.session().features()[0].body.as_ref().unwrap();
    let vertical = cadio_kernel::fillet::vertical_edges(body)[0];
    let index = body
        .edges
        .iter()
        .position(|edge| edge.id == vertical)
        .unwrap();
    w.session_mut().view_mut().selection_mut().apply_box(
        vec![Pick {
            entity: EntityId::new("f1"),
            kind: PickKind::Edge,
            index,
            depth: 0.,
        }],
        false,
    );
    assert!(w.session().selected_vertical_edges("f1").is_some());
    w.call(
        "ui.task",
        json!({"command":"doc.fillet","params":{"id":"f2","radius":1.}}),
    )
    .unwrap();
    w.call("ui.task_commit", json!({})).unwrap();
    let params = &w.session().program().last().unwrap().params;
    assert_eq!(params["id"], "f2");
    assert!(params["edges"].is_null());
}

#[test]
fn a_refusal_can_open_the_prefilled_task_without_selecting_the_body() {
    use super::native_gestures::Mounted;

    let mut app = Mounted::new(Workbench::new());
    app.call("doc.create_body", json!({})).unwrap();
    app.call("select.clear", json!({})).unwrap();
    app.call(
        "doc.chamfer",
        json!({"id":"f1","edges":[0],"distance":1000.}),
    )
    .unwrap_err();

    assert!(app.handle("outcome:refusal:open_task").enabled);
    app.press("outcome:refusal:open_task").unwrap();
    app.call("ui.task_param", json!({"key":"distance","value":1.}))
        .unwrap();
    app.press("task:commit").unwrap();
}

#[test]
fn mounted_typed_task_inputs_show_the_current_picks_and_submit_in_place() {
    use super::native_gestures::Mounted;

    let mut app = Mounted::new(Workbench::new());
    for width in [20., 30.] {
        app.call("doc.create_body", json!({"width":width})).unwrap();
    }
    app.call("select.face", json!({"entity":"f1","index":2}))
        .unwrap();
    app.call("ui.begin_push_pull", json!({})).unwrap();
    let target = "task:push_pull:id:input";
    let faces = "task:push_pull:faces:input";
    let distance = "task:push_pull:distance:input";
    assert!(!app.has(target));
    app.click("task:push_pull:advanced");
    let target_node = app.node(target);
    let distance_node = app.node(distance);
    assert_eq!(app.input_value(target), "f1");
    assert_eq!(app.input_value(faces), "[2]");

    app.call("select.face", json!({"entity":"f2","index":3}))
        .unwrap();
    assert_eq!(app.node(target), target_node);
    assert_eq!(app.node(distance), distance_node);
    assert_eq!(app.input_value(target), "f2");
    assert_eq!(app.input_value(faces), "[3]");
    app.submit(distance, "2.5");
    assert_eq!(app.input_value(distance), "2.5");

    let result = app.press("task:push_pull:confirm").unwrap();
    assert_eq!(result["result"]["id"], "f2");
    assert_eq!(result["result"]["faces"], json!([3]));
    assert_eq!(result["result"]["distance"], 2.5);
}

#[test]
fn a_pending_body_input_shows_parameter_updates_without_remounting() {
    use super::native_gestures::Mounted;

    let mut app = Mounted::new(Workbench::new());
    app.call("doc.begin_body", json!({})).unwrap();
    let width = "param:width:input";
    let node = app.node(width);
    app.call("doc.set_pending_param", json!({"key":"width","value":27.}))
        .unwrap();
    assert_eq!(app.node(width), node);
    assert_eq!(app.input_value(width), "27");
    app.submit(width, "29");
    assert_eq!(app.input_value(width), "29");
    app.press("panel:commit").unwrap();
}

#[test]
fn a_generic_task_input_tracks_gizmo_edits_and_preserves_typed_numbers() {
    use super::native_gestures::Mounted;

    let mut app = Mounted::new(Workbench::new());
    app.call("ui.task", json!({"command":"doc.create_body"}))
        .unwrap();
    let above = "task:field:above";
    let node = app.node(above);
    app.call("ui.task_param", json!({"key":"above","value":"10."}))
        .unwrap();
    assert_eq!(app.input_value(above), "10");
    app.call("ui.gizmo_set", json!({"handle":"gizmo:above","value":12.5}))
        .unwrap();
    assert_eq!(app.node(above), node);
    assert_eq!(app.input_value(above), "12.5");
    app.press("task:commit").unwrap();
    assert_eq!(
        app.state
            .borrow()
            .session()
            .program()
            .last()
            .unwrap()
            .params["above"],
        12.5
    );
}

#[test]
fn clearing_optional_directions_keeps_the_loft_editable() {
    use super::native_gestures::Mounted;

    let mut app = Mounted::new(Workbench::new());
    app.call(
        "doc.create_datum_plane",
        json!({"name":"upper","plane":"xy","offset":16.}),
    )
    .unwrap();
    let sections =
        ["xy", "upper"].map(|plane| {
            app.call("doc.create_profile",json!({
        "plane":plane, "points":[[0.,0.],[10.,0.],[10.,8.],[0.,8.]],"below":1.,"above":1.
    })).unwrap()["id"].clone()
        });
    app.call("ui.begin_loft",json!({"sections":sections,"start_tangent":"z","end_tangent":[0.,0.,1.],"name":"Transition"})).unwrap();
    for field in ["start_tangent", "end_tangent", "name"] {
        let input = format!("task:loft:{field}:input");
        assert!(!app.input_value(&input).is_empty());
        app.change_text(&input, "");
        assert_eq!(app.input_value(&input), "");
    }
    assert!(app.state.borrow().task_preview_scene().is_some());
    let result = app.press("task:loft:confirm").unwrap();
    assert_eq!(result["result"]["committed"], true);
    let wb = app.state.borrow();
    let loft = wb.session().program().last().unwrap();
    assert_eq!(loft.command, "doc.loft");
    for key in ["start_tangent", "end_tangent", "name"] {
        assert!(loft.params[key].is_null(), "{key}");
    }
}

#[test]
fn clearing_optional_mirror_name_discards_the_prior_value() {
    use super::native_gestures::Mounted;

    let mut app = Mounted::new(Workbench::new());
    app.call("doc.create_body", json!({})).unwrap();
    app.call("ui.begin_mirror", json!({"id":"f1","name":"Old label"}))
        .unwrap();
    let field = "task:mirror:name:input";
    assert_eq!(app.input_value(field), "Old label");
    app.change_text(field, "");
    assert_eq!(app.input_value(field), "");
    app.press("task:mirror:confirm").unwrap();
    let wb = app.state.borrow();
    assert!(wb.session().program().last().unwrap().params["name"].is_null());
}

#[test]
fn fillet_mode_controls_keep_the_latest_task_target_and_radius() {
    use super::native_gestures::Mounted;

    let mut app = Mounted::new(Workbench::new());
    app.call("doc.create_body", json!({})).unwrap();
    app.call("doc.create_body", json!({"width":22.})).unwrap();
    app.call(
        "ui.task",
        json!({"command":"doc.fillet","params":{"id":"f1","radius":1.}}),
    )
    .unwrap();
    app.call("select.entity", json!({"entity":"f2"})).unwrap();
    app.call("ui.task_param", json!({"key":"radius","value":2.25}))
        .unwrap();

    app.click("focus:task:options");
    let control = "task:fillet:mode:trim_at_keep_edge";
    let handle = app.handle(control);
    let params = &handle.params.unwrap()["params"];
    assert_eq!(params["id"], "f2");
    assert_eq!(params["radius"], 2.25);
    app.press(control).unwrap();
    assert_eq!(app.input_value("task:field:radius"), "2.25");
}

#[test]
fn partition_uses_the_selected_bodies_and_exposes_the_list_for_editing() {
    use super::native_gestures::Mounted;

    let mut app = Mounted::new(Workbench::new());
    for _ in 0..2 {
        app.call(
            "doc.create_body",
            json!({"width":10.,"height":10.,"below":5.,"above":5.}),
        )
        .unwrap();
    }
    app.call("doc.place", json!({"id":"f2","x":5.,"y":0.,"z":0.}))
        .unwrap();
    app.call("select.entity", json!({"entity":"f1"})).unwrap();
    app.call("select.entity", json!({"entity":"f2","additive":true}))
        .unwrap();
    let undo = app.state.borrow().session().undo_depth();
    app.call("ui.task", json!({"command":"doc.partition"}))
        .unwrap();
    assert!(app.has("task:slot:bodies"));
    app.press("task:commit").unwrap();
    let state = app.state.borrow();
    assert_eq!(state.session().undo_depth(), undo + 1);
    assert_eq!(
        state.session().program().last().unwrap().params["bodies"],
        json!(["f1", "f2"])
    );
    drop(state);
    app.call("doc.undo", json!({})).unwrap();

    app.call(
        "ui.task",
        json!({"command":"doc.partition","params":{"bodies":["f2","f1"]}}),
    )
    .unwrap();
    app.press("task:commit").unwrap();
    assert_eq!(
        app.state
            .borrow()
            .session()
            .program()
            .last()
            .unwrap()
            .params["bodies"],
        json!(["f2", "f1"])
    );
}

#[test]
fn inspector_edits_the_feature_and_history_returns_to_its_tip() {
    let mut w = Workbench::new();
    w.call(
        "doc.create_body",
        json!({"width":6.0,"height":4.0,"above":1.0,"below":1.0}),
    )
    .unwrap();
    w.call("select.entity", json!({"entity":"f1"})).unwrap();
    let prior = w.session().revision();
    w.call("doc.set_params", json!({"id":"f1","params":{"width":8.0}}))
        .unwrap();
    w.call("doc.rollback", json!({"index":0})).unwrap();
    assert_eq!(w.session().rollback(), 0);
    w.call("doc.rollback", json!({"index":1})).unwrap();
    assert!(w.session().revision() > prior);
    let f = w.session().document_feature("f1").unwrap();
    assert!(f.recipe.as_ref().unwrap().params["width"].as_f64().unwrap() > 6.0);
    assert_eq!(w.session().rollback(), 1);
}

#[test]
fn native_feature_double_click_restores_the_timeline_and_focuses_the_real_edit_control() {
    use crate::native_gestures::Mounted;
    let mut ui = Mounted::new(Workbench::new());
    ui.call(
        "doc.create_profile",
        json!({"points":[[0,0],[10,0],[10,6],[0,6]],"above":4.}),
    )
    .unwrap();
    ui.call("doc.create_body", json!({"width":12.})).unwrap();
    let (revision, undo) = {
        let w = ui.state.borrow();
        (w.session().revision(), w.session().undo_depth())
    };
    ui.call("doc.rollback", json!({"index":1})).unwrap();
    assert_eq!(ui.state.borrow().session().rollback(), 1);
    ui.call("sketch.edit", json!({"id":"f1"})).unwrap();
    assert_eq!(
        ui.call("observe.sketch", json!({})).unwrap()["edit_target"],
        "f1"
    );
    ui.call("sketch.cancel", json!({})).unwrap();
    assert_eq!(ui.state.borrow().session().revision(), revision);
    assert_eq!(ui.state.borrow().session().undo_depth(), undo);
}

#[test]
fn apply_uses_the_visible_distance_without_requiring_return() {
    use super::native_gestures::Mounted;
    let mut app = Mounted::new(Workbench::new());
    app.call(
        "doc.create_body",
        json!({"width":20,"height":10,"below":5,"above":5}),
    )
    .unwrap();
    app.call("select.face", json!({"entity":"f1","index":1}))
        .unwrap();
    let depth = app.state.borrow().session().undo_depth();
    app.call("ui.begin_push_pull", json!({})).unwrap();
    let field = "task:push_pull:distance:input";
    for text in ["2", "2.", "2.5"] {
        app.change_text(field, text);
        assert_eq!(app.input_value(field), text);
    }
    let preview = app.state.borrow().task_preview_scene().unwrap().to_vec();
    assert_eq!(app.state.borrow().session().undo_depth(), depth);
    let applied = app.press("task:push_pull:confirm").unwrap();
    assert_eq!(applied["result"]["distance"], 2.5);
    assert_eq!(app.state.borrow().session().undo_depth(), depth + 1);
    assert_eq!(
        app.state.borrow().session().scene()[0].faces,
        preview[0].faces
    );
    app.call("doc.undo", json!({})).unwrap();
    assert_eq!(app.state.borrow().session().undo_depth(), depth);
}

#[test]
fn an_incomplete_task_field_cannot_apply_an_older_value() {
    use super::native_gestures::Mounted;
    let mut app = Mounted::new(Workbench::new());
    app.call(
        "doc.create_body",
        json!({"width":20,"height":10,"below":5,"above":5}),
    )
    .unwrap();
    app.call("ui.begin_push_pull", json!({"id":"f1","faces":[1]}))
        .unwrap();
    let depth = app.state.borrow().session().undo_depth();
    let field = "task:push_pull:distance:input";
    for incomplete in ["-", "1.", "null"] {
        app.change_text(field, incomplete);
        assert!(app.press("task:push_pull:confirm").is_err());
        assert_eq!(app.input_value(field), incomplete);
        assert!(
            app.handles()
                .iter()
                .any(|h| h.name == "outcome:refusal:dismiss")
        );
    }
    assert_eq!(app.state.borrow().session().undo_depth(), depth);
    assert!(app.state.borrow().task_preview_scene().is_none());
    app.change_text(field, "-2");
    assert!(
        !app.handles()
            .iter()
            .any(|h| h.name == "outcome:refusal:dismiss")
    );
    let applied = app.press("task:push_pull:confirm").unwrap();
    assert_eq!(applied["result"]["distance"], -2.);
}

#[test]
fn direct_mode_applies_the_visible_vector_after_switching_modes() {
    use super::native_gestures::Mounted;
    let mut app = Mounted::new(Workbench::new());
    app.call(
        "doc.create_body",
        json!({"width":20,"height":10,"below":5,"above":5}),
    )
    .unwrap();
    let initial = app.state.borrow().session().scene();
    let depth = app.state.borrow().session().undo_depth();
    let plate = &initial[0];
    let top = plate.face_owners[plate.face_normals.iter().position(|n| n.z > 0.99).unwrap()];
    let cmd = "ui.begin_push_pull";
    app.call(
        cmd,
        json!({"id":"f1","faces":[top],"mode":"move","translation":[0,0,3]}),
    )
    .unwrap();
    let dz = "task:push_pull:dz:input";
    assert_eq!(app.input_value(dz).parse::<f64>().unwrap(), 3.);
    assert!(!app.has("task:push_pull:translation"));
    assert!(!app.has("task:push_pull:distance"));
    app.change_text(dz, "-");
    assert!(app.text_count("enter a finite number") > 0);
    app.change_text("task:push_pull:dx:input", "0");
    assert!(app.state.borrow().task_preview_scene().is_none());
    assert!(app.press("task:push_pull:confirm").is_err());
    app.press("task:push_pull:choose:offset").unwrap();
    assert!(!app.has("task:push_pull:dz"));
    assert!(app.has("task:push_pull:distance"));
    assert!(app.state.borrow().task_preview_scene().is_some());
    app.press("task:push_pull:choose:move").unwrap();
    app.change_text(dz, "2");
    app.call(cmd, json!({"translation":[0,0,4]})).unwrap();
    assert_eq!(app.input_value(dz).parse::<f64>().unwrap(), 4.);
    app.click("task:push_pull:advanced");
    let vector = "task:push_pull:translation:input";
    app.change_text(vector, "[0,0,1]");
    assert_eq!(app.input_value(dz).parse::<f64>().unwrap(), 1.);
    app.change_text(dz, "-2.5");
    assert_eq!(
        serde_json::from_str::<Vec<f64>>(app.input_value(vector)).unwrap(),
        vec![0., 0., -2.5]
    );
    let preview = app.state.borrow().task_preview_scene().unwrap().to_vec();
    let applied = app.press("task:push_pull:confirm").unwrap();
    assert_eq!(applied["result"]["translation"], json!([0., 0., -2.5]));
    let session = app.state.borrow();
    assert_eq!(session.session().scene(), preview);
    assert_eq!(session.session().undo_depth(), depth + 1);
    assert!((session.session().features()[0].volume().unwrap() - 1500.).abs() < 1e-6);
    drop(session);
    app.call("doc.undo", json!({})).unwrap();
    assert_eq!(app.state.borrow().session().scene(), initial);
}

#[test]
fn retargeting_clears_body_specific_chamfer_references_but_keeps_setbacks() {
    use super::native_gestures::Mounted;
    let mut app = Mounted::new(Workbench::new());
    for width in [20., 30.] {
        app.call(
            "doc.create_body",
            json!({"width":width,"height":14.,"below":6.,"above":6.}),
        )
        .unwrap();
    }
    let cmd = "ui.begin_chamfer";
    app.call(
        cmd,
        json!({"id":"f1","edges":[0],"mode":"asymmetric","distance_a":1,"distance_b":2}),
    )
    .unwrap();
    let face = "task:chamfer:face_a:input";
    let seed = "task:chamfer:seed_edge:input";
    let setback = "task:chamfer:distance_a:input";
    app.change_text(face, "0");
    app.change_text(seed, "0");
    app.change_text(setback, "1.25");
    app.call(cmd, json!({"id":"f1"})).unwrap();
    assert_eq!(app.input_value(face), "0");
    assert_eq!(app.input_value(seed), "0");
    app.call(cmd, json!({"id":"f2","edges":[0]})).unwrap();
    assert_eq!(app.input_value(face), "");
    assert_eq!(app.input_value(seed), "");
    assert_eq!(app.input_value(setback), "1.25");
    app.change_text(seed, "-");
    app.change_text(setback, "-");
    app.call(cmd, json!({"id":"f1","edges":[0]})).unwrap();
    assert_eq!(app.input_value(seed), "");
    assert_eq!(app.input_value(setback), "-");
    assert!(app.press("task:chamfer:confirm").is_err());
    app.call(cmd, json!({"id":"f2","edges":[0]})).unwrap();
    app.change_text(setback, "1.25");
    let preview = app.state.borrow().task_preview_scene().unwrap().to_vec();
    let result = app.press("task:chamfer:confirm").unwrap();
    assert_eq!(result["result"]["id"], "f2");
    assert!(result["result"]["face_a"].is_null());
    assert!(result["result"]["seed_edge"].is_null());
    assert_eq!(app.state.borrow().session().scene(), preview);
}

#[test]
fn changing_chamfer_mode_discards_an_inactive_setback_draft() {
    use super::native_gestures::Mounted;
    let mut app = Mounted::new(Workbench::new());
    app.call(
        "doc.create_body",
        json!({"width":20,"height":10,"below":5,"above":5}),
    )
    .unwrap();
    app.call(
        "ui.begin_chamfer",
        json!({"id":"f1","edges":[0],"mode":"asymmetric","distance_a":1,"distance_b":2}),
    )
    .unwrap();
    app.change_text("task:chamfer:distance_b:input", "-");
    assert!(app.press("task:chamfer:confirm").is_err());
    app.press("task:chamfer:choose:symmetric").unwrap();
    assert!(!app.has("task:chamfer:distance_b"));
    assert!(!app.has("task:chamfer:face_a"));
    app.change_text("task:chamfer:distance:input", "1");
    app.press("task:chamfer:confirm").unwrap();
    assert!((app.state.borrow().session().features()[0].volume().unwrap() - 1990.).abs() < 1e-6);
}

#[test]
fn pattern_action_is_not_a_live_text_assignment() {
    use super::native_gestures::Mounted;
    let mut app = Mounted::new(Workbench::new());
    app.call("doc.create_body", json!({})).unwrap();
    app.call("ui.begin_pattern", json!({"definition":"f1","count":3}))
        .unwrap();
    assert!(!app.has("task:pattern:toggle_mode:input"));
    app.call("ui.begin_pattern", json!({"toggle_mode":true}))
        .unwrap();
    let mode = "task:pattern:mode:input";
    assert_eq!(app.input_value(mode), "circular");
    assert_eq!(app.input_value("task:pattern:axis:input"), "z");
    app.change_text(mode, "linear");
    app.submit(mode, "linear");
    assert_eq!(app.input_value(mode), "linear");
    app.press("task:pattern:confirm").unwrap();
    assert_eq!(
        app.state
            .borrow()
            .session()
            .program()
            .last()
            .unwrap()
            .command,
        "doc.pattern_linear"
    );
}

#[test]
fn typing_a_pattern_mode_keeps_the_same_input_until_confirmation() {
    use super::native_gestures::Mounted;
    let mut app = Mounted::new(Workbench::new());
    app.call("doc.create_body", json!({})).unwrap();
    app.call(
        "ui.begin_pattern",
        json!({"definition":"f1","count":3,"axis":"z"}),
    )
    .unwrap();
    let field = "task:pattern:mode:input";
    assert_eq!(app.input_value(field), "linear");
    let node = app.node(field);
    let undo = app.state.borrow().session().undo_depth();
    for end in 1..="circular".len() {
        let prefix = &"circular"[..end];
        app.change_text(field, prefix);
        assert_eq!(app.node(field), node, "remounted while typing {prefix}");
        assert_eq!(app.input_value(field), prefix);
        if prefix != "circular" {
            assert!(app.state.borrow().task_preview_scene().is_none());
        }
    }
    app.press("task:pattern:confirm").unwrap();
    let state = app.state.borrow();
    assert_eq!(
        state.session().program().last().unwrap().command,
        "doc.pattern_circular"
    );
    assert_eq!(state.session().undo_depth(), undo + 1);
}

#[test]
fn choosing_coincident_overrides_the_cylindrical_mate_suggestion() {
    use super::native_gestures::Mounted;
    let mut app = Mounted::new(Workbench::new());
    for _ in 0..2 {
        app.call("doc.create_cylinder", json!({"radius":4,"height":12}))
            .unwrap();
    }
    let wall = {
        let bench = app.state.borrow();
        let body = bench.session().features()[0].body.as_ref().unwrap();
        body.shells[0]
            .faces
            .iter()
            .position(|f| {
                matches!(
                    body.surface(f.surface),
                    Some(cadio_model::SurfaceDef::Cylinder { .. })
                )
            })
            .unwrap()
    };
    app.call("ui.mate_wizard", json!({})).unwrap();
    for entity in ["f1", "f2"] {
        app.call("select.face", json!({"entity":entity,"index":wall}))
            .unwrap();
    }
    assert_eq!(
        app.call("ui.mate_wizard", json!({})).unwrap()["kind"]["kind"],
        "concentric"
    );
    app.press("task:ui.mate_wizard:kind:coincident").unwrap();
    app.press("task:ui.mate_wizard:confirm").unwrap();
    assert_eq!(
        app.state.borrow().session().mates()[0].kind,
        cadio_model::mate::MateKind::Coincident
    );
}

#[test]
fn standalone_preview_applies_the_visible_size_and_guards_all_fields() {
    use super::native_gestures::Mounted;
    let mut ui = Mounted::new(Workbench::new());
    ui.call("doc.begin_body", json!({})).unwrap();
    let width = "param:width:input";
    let height = "param:height:input";
    ui.change_text(width, "27");
    assert_eq!(
        ui.state.borrow().session().pending().unwrap().recipe.params["width"].as_f64(),
        Some(27.)
    );
    for invalid in ["-", "1e99", ""] {
        ui.change_text(width, invalid);
        ui.change_text(height, "30");
        assert!(ui.press("panel:commit").is_err());
        assert_eq!(ui.input_value(width), invalid);
        assert_eq!(ui.state.borrow().session().undo_depth(), 0);
    }
    ui.change_text(width, "27");
    ui.press("panel:commit").unwrap();
    assert_eq!(
        ui.state.borrow().session().features()[0]
            .recipe
            .as_ref()
            .unwrap()
            .params["width"]
            .as_f64(),
        Some(27.)
    );
    ui.call("doc.undo", json!({})).unwrap();
    ui.call("doc.begin_body", json!({})).unwrap();
    ui.change_text(width, "-");
    ui.press("panel:cancel").unwrap();
    ui.call("doc.begin_body", json!({})).unwrap();
    assert_eq!(ui.input_value(width), "20");
    ui.press("panel:commit").unwrap();
}

#[test]
fn mate_preview_applies_the_visible_value_after_correction() {
    use super::native_gestures::Mounted;
    let mut ui = Mounted::new(Workbench::new());
    for _ in 0..2 {
        ui.call("doc.create_body", json!({})).unwrap();
    }
    ui.call("ui.mate_wizard",json!({"id":"j","parent_entity":"f1","parent_face":1,"child_entity":"f2","child_face":0,"kind":{"kind":"distance","value":2.5}})).unwrap();
    ui.call("ui.mate_wizard", json!({"commit":true})).unwrap();
    let depth = ui.state.borrow().session().undo_depth();
    ui.call("ui.mate_preview", json!({"id":"j","value":5.0}))
        .unwrap();
    assert!(ui.state.borrow().task_preview_scene().is_some());
    ui.call("doc.set_mate_value", json!({"id":"j","value":6.5}))
        .unwrap();
    let value = || ui.state.borrow().session().mates()[0].kind.scalar_value();
    assert_eq!(value(), Some(6.5));
    assert_eq!(ui.state.borrow().session().undo_depth(), depth + 1);
    ui.call("doc.undo", json!({})).unwrap();
    assert_eq!(
        ui.state.borrow().session().mates()[0].kind.scalar_value(),
        Some(2.5)
    );
}

#[test]
fn resizing_both_sides_replaces_their_drafts_but_keeps_other_invalid_input() {
    use super::native_gestures::Mounted;
    let mut ui = Mounted::new(Workbench::new());
    ui.call("doc.begin_body", json!({})).unwrap();
    ui.change_text("param:width:input", "-");
    ui.change_text("param:above:input", "2");
    ui.change_text("param:below:input", "-");
    ui.call("doc.preview_body_size", json!({"size":7})).unwrap();
    for field in ["param:above:input", "param:below:input"] {
        assert_eq!(ui.input_value(field).parse::<f64>().unwrap(), 7.);
    }
    assert!(ui.press("panel:commit").is_err());
    ui.change_text("param:width:input", "20");
    ui.press("panel:commit").unwrap();
    let state = ui.state.borrow();
    let params = &state.session().features()[0]
        .recipe
        .as_ref()
        .unwrap()
        .params;
    for key in ["above", "below"] {
        assert_eq!(params[key].as_f64(), Some(7.));
    }
}

#[test]
fn inspector_appearance_panel_assigns_and_resets_per_body_pbr_materials() {
    use super::native_gestures::Mounted;

    let mut ui = Mounted::new(Workbench::new());
    ui.call("doc.create_body", json!({ "width": 20., "height": 12. }))
        .unwrap();
    ui.call("select.entity", json!({ "entity": "f1" })).unwrap();

    // Opening the Focus Material popover exposes studio + engineering PBR presets.
    assert!(ui.has("focus:rail:material"));
    ui.click("focus:rail:material");
    assert!(ui.has("focus:material_popover"));

    // Assigning Carbon Fiber applies a per-body override to selected `f1` and reveals Reset.
    ui.press("focus:material:carbon_fiber").unwrap();
    assert_eq!(
        ui.state
            .borrow()
            .session()
            .entity_materials()
            .get("f1")
            .map(String::as_str),
        Some("carbon_fiber")
    );
    assert!(ui.has("focus:material:reset"));

    // Clicking Reset clears `f1`'s override back to global inheritance.
    ui.press("focus:material:reset").unwrap();
    assert!(
        !ui.state
            .borrow()
            .session()
            .entity_materials()
            .contains_key("f1")
    );
}

fn plates_sharing_width() -> super::native_gestures::Mounted {
    use super::native_gestures::Mounted;
    let mut ui = Mounted::sized(Workbench::new(), 1440., 900.);
    ui.call("doc.set_parameter", json!({"name":"pitch","expr":"12"}))
        .unwrap();
    for target in ["h1.width", "h2.width"] {
        ui.call("doc.create_body", json!({"width":12,"height":6}))
            .unwrap();
        ui.call(
            "doc.bind_parameter",
            json!({"target":target,"expr":"pitch"}),
        )
        .unwrap();
    }
    ui
}

#[test]
fn changing_one_inspector_field_preserves_its_siblings_binding() {
    let mut ui = plates_sharing_width();
    ui.call("doc.set_params", json!({"id":"f1","params":{"height":10}}))
        .unwrap();
    ui.call("doc.set_parameter", json!({"name":"pitch","expr":"18"}))
        .unwrap();
    let state = ui.state.borrow();
    let doc = state.session();
    let params = &doc.features()[0].recipe.as_ref().unwrap().params;
    assert_eq!(params["height"].as_f64(), Some(10.));
    assert_eq!(params["width"].as_f64(), Some(18.));
    assert_eq!(
        doc.binding_for_feature_param("f1", "width"),
        Some(("h1.width", "pitch"))
    );
}

#[test]
fn a_literal_width_releases_the_inspector_from_a_shared_parameter_even_at_the_same_value() {
    let mut ui = plates_sharing_width();
    ui.call("doc.set_params", json!({"id":"f1","params":{"width":12}}))
        .unwrap();
    ui.call("doc.set_params", json!({"id":"f1","params":{"width":20}}))
        .unwrap();
    let state = ui.state.borrow();
    let doc = state.session();
    let width = |id: &str| {
        doc.document_feature(id)
            .unwrap()
            .recipe
            .as_ref()
            .unwrap()
            .params["width"]
            .as_f64()
    };
    assert_eq!(width("f1"), Some(20.));
    assert_eq!(width("f2"), Some(12.));
    assert_eq!(doc.parameters()["pitch"], "12");
    assert_eq!(doc.binding_for_feature_param("f1", "width"), None);
    assert_eq!(
        doc.binding_for_feature_param("f2", "width"),
        Some(("h2.width", "pitch"))
    );
}

#[test]
fn the_inspector_edits_the_active_width_through_a_design_alias() {
    use super::native_gestures::Mounted;
    let mut ui = Mounted::sized(Workbench::new(), 1440., 900.);
    let source = r#"use cadio_design::Part;
        pub fn plate() -> Part {
            Part::new("plate").box_("base",10.0,6.0,2.0,2.0).fillet("round","base",1.0)
        }"#;
    ui.call("doc.apply_rust_dsl", json!({"source":source}))
        .unwrap();
    ui.call(
        "doc.set_params",
        json!({"id":"plate/round","params":{"width":12}}),
    )
    .unwrap();
    for (name, target) in [("stock", "plate/base.width"), ("span", "h3.params.width")] {
        ui.call("doc.set_parameter", json!({"name":name,"expr":"12"}))
            .unwrap();
        ui.call("doc.bind_parameter", json!({"target":target,"expr":name}))
            .unwrap();
    }
    ui.call("doc.set_parameter", json!({"name":"span","expr":"16"}))
        .unwrap();
    let state = ui.state.borrow();
    let doc = state.session();
    assert_eq!(doc.parameters()["stock"], "12");
    assert_eq!(doc.evaluated_parameters()["span"], 16.);
    assert_eq!(
        doc.features()[0].recipe.as_ref().unwrap().params["width"].as_f64(),
        Some(16.)
    );
}

#[test]
fn refusal_card_anchors_single_line_at_bottom_and_hides_edit_params_for_non_task_commands() {
    use super::native_gestures::Mounted;
    let mut app = Mounted::new(Workbench::new());
    // Trigger a long-path refusal on the Start Screen using a non-parameterized command (`ui.open_tab`).
    let missing = "/tmp/pi_solidcraft_ee_07_neg_pcb_stale_revision_a3_very_long_directory_name_to_test_single_line_truncation/doc.cadio";
    assert!(app.call("ui.open_tab", json!({"path": missing})).is_err());

    let card = app.handle("outcome:refusal_card");
    let appbar = app.handle("appbar:switcher");
    // Must anchor at the bottom of the window rather than directly under the app bar.
    assert!(
        card.y > appbar.y + 400.0,
        "refusal card should sit at the bottom of the window, got y={} vs appbar y={}",
        card.y,
        appbar.y
    );
    // Must remain strictly single-line even with a long refusal path.
    assert!(
        (card.height - 32.0).abs() <= 2.0,
        "refusal card must stay fixed single-line height (~32px), got {}",
        card.height
    );
    // Non-parameterized commands (`ui.open_tab`) must not show a broken `Edit parameters` button.
    assert!(
        !app.has("outcome:refusal:open_task"),
        "ui.open_tab refusal must omit Edit parameters button"
    );
    assert!(app.has("outcome:refusal:dismiss"));
}
