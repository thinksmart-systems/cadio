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
        assert!(app.state.borrow().session().entity_bounds("f2").is_none());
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

#[test]
fn placed_definitions_leave_the_view_but_can_still_be_shown_for_editing() {
    let visible = |w: &Workbench| {
        w.session()
            .scene()
            .into_iter()
            .filter(|e| e.visible)
            .map(|e| e.id.to_string())
            .collect::<Vec<_>>()
    };
    for (command, params, ids) in [
        (
            "doc.occurrence",
            json!({"definition":"f1","x":60}),
            vec!["f2"],
        ),
        (
            "doc.pattern_linear",
            json!({"definition":"f1","count":2,"spacing":40,"direction":[1,0,0]}),
            vec!["f2", "f3"],
        ),
        (
            "doc.pattern_circular",
            json!({"definition":"f1","count":2,"axis":[0,0,1],"origin":[40,0,0],"angle_degrees":360}),
            vec!["f2", "f3"],
        ),
    ] {
        let mut w = Workbench::new();
        w.call("doc.create_body", json!({})).unwrap();
        w.call(command, params).unwrap();
        assert_eq!(visible(&w), ids, "{command}");
        assert_eq!(w.session().bom()[0].quantity as usize, ids.len());
        w.call("doc.undo", json!({})).unwrap();
        assert_eq!(visible(&w), ["f1"]);
        w.call("doc.redo", json!({})).unwrap();
        assert_eq!(visible(&w), ids);
        let project = json!({"entity":"f1","edge":0});
        w.call("sketch.begin", json!({"plane":"xy"})).unwrap();
        let err = w
            .call("sketch.project_edge", project.clone())
            .err()
            .unwrap();
        assert!(err.to_string().contains("hidden"), "{err}");
        w.call("sketch.cancel", json!({})).unwrap();
        w.call("doc.set_hidden", json!({"id":"f1","hidden":false}))
            .unwrap();
        w.call("sketch.begin", json!({"plane":"xy"})).unwrap();
        w.call("sketch.project_edge", project).unwrap();
        w.call("sketch.cancel", json!({})).unwrap();
        w.call("doc.occurrence", json!({"definition":"f1","x":120}))
            .unwrap();
        assert!(visible(&w).contains(&"f1".to_owned()));
        assert_eq!(w.session().bom()[0].quantity as usize, ids.len() + 1);
    }
}

#[test]
fn nested_placements_draw_the_real_leaf_in_the_outer_frame() {
    let mut w = Workbench::new();
    w.call(
        "doc.create_body",
        json!({"width":20,"height":10,"below":5,"above":5}),
    )
    .unwrap();
    w.call(
        "doc.occurrence",
        json!({"definition":"f1","x":40,"quantity":3}),
    )
    .unwrap();
    w.call(
        "doc.occurrence",
        json!({"definition":"f2","x":80,"spin":90,"quantity":2}),
    )
    .unwrap();
    let check = |w: &Workbench| {
        let scene = w.session().scene();
        let visible: Vec<_> = scene.iter().filter(|e| e.visible).collect();
        assert_eq!(
            visible.iter().map(|e| e.id.to_string()).collect::<Vec<_>>(),
            ["f3"]
        );
        assert_eq!(w.session().bom()[0].quantity, 6);
        let drawing = w.session().drawing_scene();
        assert_eq!(drawing.len(), 1);
        assert_eq!(drawing[0].0, "f3");
        let centre = cadio_kernel::mass::centroid(&drawing[0].1).unwrap();
        assert!((centre.x - 80.).abs() < 1e-6 && (centre.y - 40.).abs() < 1e-6);
        let bounds = visible[0].bounds().unwrap();
        assert!(
            (bounds.min.x - 75.).abs() < 1e-5 && (bounds.max.x - 85.).abs() < 1e-5,
            "{bounds:?}"
        );
        assert!(
            (bounds.min.y - 30.).abs() < 1e-5 && (bounds.max.y - 50.).abs() < 1e-5,
            "{bounds:?}"
        );
    };
    check(&w);
    w.call("doc.undo", json!({})).unwrap();
    let scene = w.session().scene();
    let inner = scene.iter().find(|e| e.visible).unwrap();
    assert_eq!(inner.id.to_string(), "f2");
    assert!((inner.bounds().unwrap().min.x - 30.).abs() < 1e-5);
    w.call("doc.redo", json!({})).unwrap();
    check(&w);

    let dir = super::tab_contract::TempDirGuard::new("nested-placements");
    let path = dir.0.join("motor.cadio");
    w.call("doc.save", json!({"path":path})).unwrap();
    let mut reopened = Workbench::new();
    reopened.call("doc.open", json!({"path":path})).unwrap();
    check(&reopened);
}

#[test]
fn redirecting_a_placement_hides_the_new_definition_only_after_validation() {
    let mut w = Workbench::new();
    for width in [20., 40.] {
        w.call("doc.create_body", json!({"width":width})).unwrap();
    }
    w.call("doc.occurrence", json!({"definition":"f1","x":65}))
        .unwrap();
    let redirect = |id| json!({"id":"f3","params":{"definition":id}});
    assert!(w.call("doc.set_params", redirect("f3")).is_err());
    assert!(w.session().entity_bounds("f2").is_some());
    w.call("doc.set_params", redirect("f2")).unwrap();
    assert!(w.session().entity_bounds("f2").is_none());
    assert_eq!(w.session().entity_bounds("f3").unwrap().min.x, 45.);
    w.call("doc.undo", json!({})).unwrap();
    assert!(w.session().entity_bounds("f2").is_some());
    assert_eq!(w.session().entity_bounds("f3").unwrap().min.x, 55.);
}

#[test]
fn nested_diameter_follows_the_leaf_through_save_and_rebuild() {
    let dir = super::tab_contract::TempDirGuard::new("nested-diameter");
    let path = dir.0.join("motor.cadio");
    let svg = dir.0.join("motor.svg");
    let mut w = Workbench::new();
    for (command, params) in [
        ("doc.create_cylinder", json!({"radius":4,"height":10})),
        (
            "doc.create_drawing_sheet",
            json!({"name":"sheet","size":"a4"}),
        ),
        (
            "doc.add_drawing_view",
            json!({"sheet":"sheet","view":"top","kind":"orthographic","direction":"top"}),
        ),
        ("doc.occurrence", json!({"definition":"f1","x":40})),
        (
            "doc.occurrence",
            json!({"definition":"f2","x":80,"spin":90}),
        ),
        (
            "doc.add_drawing_annotation",
            json!({"sheet":"sheet","view":"top","kind":"diameter","body":"f3"}),
        ),
        ("doc.save", json!({"path":path})),
    ] {
        w.call(command, params).unwrap();
    }
    let export = |w: &mut Workbench| {
        assert!(
            w.session()
                .resolve_drawing_sheet("sheet", false)
                .unwrap()
                .curves
                > 0
        );
        w.call(
            "doc.export_drawing_sheet",
            json!({"sheet":"sheet","path":svg}),
        )
        .unwrap();
        std::fs::read_to_string(&svg).unwrap()
    };
    let original = export(&mut w);
    assert!(original.contains("Ø8.00"));
    let mut reopened = Workbench::new();
    reopened.call("doc.open", json!({"path":path})).unwrap();
    assert_eq!(export(&mut reopened), original);
    reopened
        .call("doc.set_params", json!({"id":"f1","params":{"radius":6}}))
        .unwrap();
    assert!(export(&mut reopened).contains("Ø12.00"));
    reopened.call("doc.undo", json!({})).unwrap();
    assert_eq!(export(&mut reopened), original);
}

#[test]
fn hidden_definitions_collapse_to_bottom_and_mate_bindings_separate_from_parameters() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 960.);
    // Create a hidden definition body and two visible occurrences.
    app.call(
        "doc.create_body",
        json!({"width":20.,"height":10.,"below":5.,"above":5.}),
    )
    .unwrap();
    app.call("doc.set_hidden", json!({"id":"f1","hidden":true}))
        .unwrap();
    app.call(
        "doc.occurrence",
        json!({"definition":"f1","quantity":1,"x":40.}),
    )
    .unwrap();
    app.call(
        "doc.occurrence",
        json!({"definition":"f1","quantity":1,"x":80.}),
    )
    .unwrap();

    // Visible occurrences appear directly; hidden definition is collapsed under `tree:hidden_definitions`.
    let occ_handle = app.handle("tree:feature:f2");
    let hidden_group = app.handle("tree:hidden_definitions");
    assert!(
        occ_handle.y < hidden_group.y,
        "visible occurrence ({}) should appear above Hidden / Definitions ({})",
        occ_handle.y,
        hidden_group.y
    );
    assert!(
        !app.has("tree:feature:f1"),
        "hidden definition should be collapsed by default"
    );

    // Add a user parameter, a normal feature binding, and a mate binding.
    app.call("doc.set_parameter", json!({"name":"lift","expr":"1.4"}))
        .unwrap();
    app.call(
        "doc.bind_parameter",
        json!({"record_id":"h1","field":"width","expr":"lift * 10"}),
    )
    .unwrap();
    app.call(
        "doc.mate",
        json!({
            "id": "m1",
            "parent": {"entity": "f2", "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0]},
            "child": {"entity": "f3", "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0]},
            "kind": {"kind": "slider", "offset": 0.0}
        }),
    )
    .unwrap();
    let mate_record_id = app
        .state
        .borrow()
        .session()
        .program()
        .last()
        .unwrap()
        .id
        .clone();
    app.call(
        "doc.bind_parameter",
        json!({"record_id": mate_record_id, "field": "kind.offset", "expr": "lift * 0.5"}),
    )
    .unwrap();

    // Feature parameter binding stays visible under PARAMETERS; mate binding is separated
    // into its own collapsed MATE BINDINGS section.
    assert!(app.has("inspector:parameters"));
    assert!(app.has("binding:h1.width"));
    assert!(app.has("inspector:mate_bindings"));
    assert!(
        !app.has(&format!("binding:{mate_record_id}.kind.offset")),
        "mate binding should be collapsed inside MATE BINDINGS by default"
    );
}

#[test]
fn toggle_text_switches_to_code_view_and_windows_large_source_fast() {
    let mut app = Mounted::sized(Workbench::new(), 1440., 960.);
    app.call(
        "doc.create_body",
        json!({"width":20.,"height":10.,"below":5.,"above":5.}),
    )
    .unwrap();
    app.call("ui.toggle_text", json!({})).unwrap();
    assert!(
        app.has("text:pane"),
        "ui.toggle_text must mount the Code/Source pane"
    );
    assert!(
        app.has("source:program") || app.has("source:rust"),
        "Code/Source content must be visible after ui.toggle_text"
    );
    app.call("ui.toggle_text", json!({})).unwrap();
    assert!(
        !app.has("text:pane"),
        "second ui.toggle_text must close the Code/Source pane"
    );
}
