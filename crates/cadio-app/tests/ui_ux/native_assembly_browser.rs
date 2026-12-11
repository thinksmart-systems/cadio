use crate::native_gestures::Mounted;
use cadio_app::shell_nsh::state::Workbench;
use serde_json::json;

#[test]
fn bill_groups_placements_by_definition_and_the_nested_tree_rows_are_selectable() {
    let mut app = Mounted::new(Workbench::new());
    app.call(
        "doc.create_body",
        json!({"width":20.,"height":10.,"below":5.,"above":5.}),
    )
    .unwrap();
    for (definition, quantity, x) in [("f1", 3, 40.), ("f1", 2, 60.), ("f2", 2, 80.)] {
        app.call(
            "doc.occurrence",
            json!({ "definition": definition, "quantity":quantity, "x":x }),
        )
        .unwrap();
    }
    app.call("ui.toggle_bom", json!({})).unwrap();
    let pane = app.handle("bom");
    let row = app.handle("bom:row:f1");
    assert!(
        row.width > 0.
            && row.height > 0.
            && row.x >= pane.x - 1.
            && row.x + row.width <= pane.x + pane.width + 1.
    );
    let bom = app.state.borrow().session().bom();
    assert_eq!(bom.len(), 1);
    assert_eq!(bom[0].quantity, 8);
    assert!(app.text_count("×8 · 16000.00 mm³") > 0);
    assert_eq!(
        app.handles()
            .iter()
            .filter(|h| h.name.starts_with("bom:row:"))
            .count(),
        bom.len()
    );
    let viewport = app.handle("viewport");
    for id in ["f2", "f3", "f4"] {
        let h = app.handle(&format!("tree:feature:{id}"));
        assert!(h.height >= 22. && h.width > 0. && h.x + h.width <= viewport.x + 1.);
        app.click(&format!("tree:feature:{id}"));
        assert_eq!(app.state.borrow().session().selected_feature_id(), Some(id));
    }
    app.click("tree:vis:f4");
    assert!(
        app.state
            .borrow()
            .session()
            .document_feature("f4")
            .unwrap()
            .hidden
    );
    app.call("ui.toggle_bom", json!({})).unwrap();
    assert!(
        !app.handles()
            .iter()
            .any(|h| h.name == "bom" || h.name.starts_with("bom:row:"))
    );
}

#[test]
fn topology_reattachment_selects_its_recorded_body_in_the_provenance_inspector() {
    let mut app = Mounted::sized(Workbench::new(), 1280., 1080.);
    app.call(
        "doc.create_body",
        json!({"width":20.,"height":20.,"below":5.,"above":5.}),
    )
    .unwrap();
    app.call("doc.chamfer", json!({"id":"f1","edges":[0],"distance":1.}))
        .unwrap();
    let face = app
        .state
        .borrow()
        .session()
        .document_feature("f1")
        .unwrap()
        .body
        .as_ref()
        .unwrap()
        .shells[0]
        .faces[0]
        .id
        .value();
    let shell = app.call("doc.shell", json!({"id":"f1","wall":1.})).unwrap();
    app.call(
        "doc.offset_faces",
        json!({"id":shell["id"],"faces":[face],"distance":0.25}),
    )
    .unwrap();
    let record = app.call("observe.brep_scope", json!({})).unwrap()["rebinds"][0].clone();
    app.call("select.clear", json!({})).unwrap();
    app.call("ui.provenance_toggle", json!({"collapsed":false}))
        .unwrap();
    let row = app.handle("inspector:rebind:0");
    assert!(app.has("inspector:rebinds") && row.height > 0. && row.y + row.height <= 1080.);
    assert!(app.text_count(record["method"].as_str().unwrap()) > 0);
    app.click("inspector:rebind:0");
    assert_eq!(
        app.state.borrow().session().selected_feature_id(),
        record["target_feature"].as_str()
    );
    app.call("ui.provenance_toggle", json!({"collapsed":true}))
        .unwrap();
    assert!(!app.has("inspector:rebinds"));
}
