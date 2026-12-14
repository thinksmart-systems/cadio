use cadio_model::{Document, DocumentId, Record, Unit, merge::merge};
use serde_json::json;

#[track_caller]
fn conflict(base: &Document, left: &Document, right: &Document) -> String {
    merge(base, left, right)
        .expect_err("expected a merge conflict")
        .target
}

fn plate() -> Document {
    let mut doc = Document::new(
        DocumentId::new("motor").expect("valid plate identity"),
        "Plate",
        Unit::Millimetre,
    );
    doc.push(
        Record::new(
            "h1",
            "doc.create_body",
            json!({"width":60,"height":36,"above":4,"below":4}),
        )
        .resolving("created", ["f1".into()]),
    );
    doc
}

#[test]
fn independent_dimensions_on_one_record_merge_in_either_direction() {
    let base = plate();
    let (mut a, mut b) = (base.clone(), base.clone());
    a.program[0].params["width"] = json!(70);
    b.program[0].params["height"] = json!(40);
    let result = merge(&base, &a, &b).unwrap();
    assert_eq!(
        result.program[0].params,
        json!({"width":70,"height":40,"above":4,"below":4})
    );
    assert_eq!(result, merge(&base, &b, &a).unwrap());
    assert_eq!(merge(&base, &a, &a).unwrap(), a);
    assert_eq!(Document::parse(&result.to_text()).unwrap(), result);
    b.program[0].params["width"] = json!(72);
    assert_eq!(conflict(&base, &a, &b), "h1.width");
    b.program.clear();
    assert_eq!(conflict(&base, &a, &b), "h1");
}

#[test]
fn interactive_parameter_changes_share_a_target_but_new_features_cannot_share_an_id() {
    let base = plate();
    let (mut a, mut b) = (base.clone(), base.clone());
    for (doc, params) in [
        (&mut a, json!({"width":70})),
        (&mut b, json!({"height":40})),
    ] {
        doc.push(
            Record::new("h2", "doc.set_params", json!({"id":"f1","params":params}))
                .resolving("target", ["f1".into()]),
        );
    }
    assert_eq!(
        merge(&base, &a, &b).unwrap().program[1].params["params"],
        json!({"width":70,"height":40})
    );
    b.program[1].params["params"]["width"] = json!(72);
    assert_eq!(conflict(&base, &a, &b), "h2.params.width");
    b.program[1].params["id"] = json!("f2");
    assert_eq!(conflict(&base, &a, &b), "h2");
    for d in [&mut a, &mut b] {
        d.program[1].command = "doc.create_body".into();
    }
    assert!(merge(&base, &a, &b).is_err());
}

#[test]
fn reject_ambiguous_contexts_and_new_input_cycles() {
    let mut base = plate();
    base.parameters = [("width".into(), "60".into()), ("gap".into(), "10".into())].into();
    let (mut a, mut b) = (base.clone(), base.clone());
    a.parameters.insert("width".into(), "gap * 6".into());
    b.parameters.insert("gap".into(), "width / 6".into());
    assert_eq!(conflict(&base, &a, &b), "inputs");
    a.units = Unit::Inch;
    assert_eq!(conflict(&base, &a, &base), "! units");
    b.id = DocumentId::new("other").unwrap();
    assert_eq!(conflict(&base, &base, &b), "! id");
}

#[test]
fn an_appended_inspector_edit_cannot_mask_an_edit_of_the_original_width() {
    let base = plate();
    let (mut a, mut b) = (base.clone(), base.clone());
    a.program[0].params["width"] = json!(65);
    b.push(Record::new(
        "h2",
        "doc.set_params",
        json!({"id":"f1","params":{"width":70}}),
    ));
    assert_eq!(conflict(&base, &a, &b), "feature.f1.width");
    b.program[1].params["params"] = json!({"height":40});
    let doc = merge(&base, &a, &b).unwrap();
    assert_eq!(doc.program[0].params["width"], 65);
    assert_eq!(doc.program[1].params["params"]["height"], 40);
    b.bindings.insert("h1.width".into(), "80".into());
    assert_eq!(conflict(&base, &a, &b), "h1.width");
}

#[test]
fn a_configuration_switch_and_a_default_edit_share_the_same_bound_values() {
    let mut base = plate();
    base.parameters.insert("span".into(), "60".into());
    base.bindings.insert("h1.width".into(), "span".into());
    base.program[0].params["points"] = json!([[0, 0], [30, 4]]);
    base.bindings
        .insert("h1.points[1][0]".into(), "span / 2".into());
    let mut wide = cadio_model::Configuration::default();
    wide.parameters.insert("span".into(), 70.);
    base.configurations.insert("wide".into(), wide);
    base.resolve_bindings().unwrap();
    let (mut a, mut b) = (base.clone(), base.clone());
    a.parameters.insert("span".into(), "65".into());
    b.active_configuration = Some("wide".into());
    a.resolve_bindings().unwrap();
    b.resolve_bindings().unwrap();
    let mut result = merge(&base, &a, &b).unwrap();
    assert_eq!(result, merge(&base, &b, &a).unwrap());
    assert_eq!(result.program[0].params["width"], 70.);
    assert_eq!(result.program[0].params["points"][1][0], 35.);
    result.active_configuration = None;
    result.resolve_bindings().unwrap();
    assert_eq!(result.program[0].params["width"], 65.);
    assert_eq!(result.program[0].params["points"][1][0], 32.5);
    b.parameters.insert("span".into(), "68".into());
    assert_eq!(conflict(&base, &a, &b), "! param.span");
}

#[test]
fn merged_formulas_recompute_numbers_that_neither_branch_had() {
    let mut base = plate();
    base.parameters = [("span".into(), "70".into()), ("gap".into(), "10".into())].into();
    base.push(Record::new(
        "h2",
        "doc.set_params",
        json!({"id":"f1","params":{"width":60}}),
    ));
    base.bindings
        .insert("h2.params.width".into(), "span - gap".into());
    base.resolve_bindings().unwrap();
    let (mut a, mut b) = (base.clone(), base.clone());
    a.parameters.insert("span".into(), "75".into());
    b.parameters.insert("gap".into(), "12".into());
    a.resolve_bindings().unwrap();
    b.resolve_bindings().unwrap();
    let result = merge(&base, &a, &b).unwrap();
    assert_eq!(result.program[1].params["params"]["width"], 63.);
    assert_eq!(result, merge(&base, &b, &a).unwrap());
}

fn append_width(doc: &mut Document, id: &str, width: i32) {
    doc.push(Record::new(
        id,
        "doc.set_params",
        json!({"id":"f1","params":{"width":width}}),
    ));
}

#[test]
fn a_later_assignment_cannot_hide_a_bound_inspector_edit() {
    let mut base = plate();
    append_width(&mut base, "h2", 60);
    base.bindings.insert("h2.params.width".into(), "60".into());
    let (mut a, mut b) = (base.clone(), base.clone());
    a.bindings.insert("h2.params.width".into(), "65".into());
    append_width(&mut b, "h3", 70);
    assert_eq!(conflict(&base, &a, &b), "feature.f1.width");
}

#[test]
fn an_override_cannot_hide_a_change_to_a_named_dimension_input() {
    let mut base = plate();
    base.parameters = [
        ("pitch".into(), "30".into()),
        ("span".into(), "pitch * 2".into()),
    ]
    .into();
    base.bindings.insert("h1.width".into(), "span".into());
    let (mut a, mut b) = (base.clone(), base.clone());
    append_width(&mut b, "h2", 70);
    a.parameters.insert("span".into(), "65".into());
    assert_eq!(conflict(&base, &a, &b), "feature.f1.width");
    a = base.clone();
    a.parameters.insert("pitch".into(), "32".into());
    assert_eq!(conflict(&base, &b, &a), "feature.f1.width");
    b.program[1].params["params"] = json!({"height":40});
    let result = merge(&base, &a, &b).unwrap();
    assert_eq!(result.program[0].params["width"], 64.);
}

#[test]
fn an_inactive_override_is_protected_but_a_retained_dependency_can_merge() {
    let mut base = plate();
    base.parameters.insert("span".into(), "60".into());
    base.bindings.insert("h1.width".into(), "span".into());
    let mut wide = cadio_model::Configuration::default();
    wide.parameters.insert("span".into(), 70.);
    base.configurations.insert("wide".into(), wide);
    let (mut a, mut b) = (base.clone(), base.clone());
    a.configurations
        .get_mut("wide")
        .unwrap()
        .parameters
        .insert("span".into(), 72.);
    append_width(&mut b, "h2", 75);
    assert_eq!(conflict(&base, &a, &b), "feature.f1.width");
    b.bindings
        .insert("h2.params.width".into(), "span + 5".into());
    let mut result = merge(&base, &a, &b).unwrap();
    result.active_configuration = Some("wide".into());
    result.resolve_bindings().unwrap();
    assert_eq!(result.program[1].params["params"]["width"], 77.);
}

#[test]
fn keeping_a_binding_name_cannot_hide_a_disconnected_dependency() {
    let mut base = plate();
    base.parameters = [
        ("pitch".into(), "30".into()),
        ("span".into(), "pitch * 2".into()),
    ]
    .into();
    base.bindings.insert("h1.width".into(), "span".into());
    let (mut a, mut b) = (base.clone(), base.clone());
    a.parameters.insert("pitch".into(), "32".into());
    b.parameters.insert("span".into(), "70".into());
    for (left, right) in [(&a, &b), (&b, &a)] {
        assert_eq!(conflict(&base, left, right), "feature.f1.width");
    }
    // Disconnecting and editing the input together is one author's decision.
    b.parameters.insert("pitch".into(), "35".into());
    assert_eq!(
        merge(&base, &b, &base).unwrap().program[0].params["width"],
        70.
    );
}

#[test]
fn inspector_replacements_cannot_hide_a_profile_edit_or_a_bound_coordinate() {
    let mut base = plate();
    base.program[0].command = "doc.create_profile".into();
    base.program[0].params = json!({
        "points":[[0,0],[20,0],[20,10],[0,10]],"above":4,"below":4,"name":"Motor plate"
    });
    let mut b = base.clone();
    b.push(Record::new(
        "h2",
        "doc.set_params",
        json!({
            "id":"f1","params":{"points":[[0,0],[25,0],[20,10],[0,10]]}
        }),
    ));
    let mut a = base.clone();
    a.program[0].params["points"][2][0] = json!(24);
    for (left, right) in [(&a, &b), (&b, &a)] {
        assert_eq!(conflict(&base, left, right), "feature.f1.points");
    }
    for doc in [&mut base, &mut a, &mut b] {
        doc.parameters.insert("span".into(), "20".into());
        doc.bindings.insert("h1.points[2][0]".into(), "span".into());
    }
    a.parameters.insert("span".into(), "24".into());
    assert_eq!(conflict(&base, &a, &b), "feature.f1.points");
    b.program[1].params["params"] = json!({"above":6});
    let result = merge(&base, &a, &b).unwrap();
    assert_eq!(result.program[0].params["points"][2][0], 24.);
    assert_eq!(result.program[1].params["params"]["above"], 6);
}

#[test]
fn a_later_replacement_cannot_hide_an_edit_to_the_same_feature_state() {
    for (command, field, before, edited, replacement) in [
        ("doc.place", "x", json!(10), json!(20), json!(30)),
        (
            "doc.rename_feature",
            "name",
            json!("A"),
            json!("B"),
            json!("C"),
        ),
        (
            "doc.set_hidden",
            "hidden",
            json!(true),
            json!(false),
            json!(true),
        ),
    ] {
        let write = |id, value| {
            Record::new(id, command, json!({"id":"f1", (field):value}))
                .resolving("target", ["f1".into()])
        };
        let mut base = plate();
        base.push(write("h2", before));
        let (mut a, mut b) = (base.clone(), base.clone());
        a.program[1] = write("h2", edited);
        b.push(write("h3", replacement));
        for (left, right) in [(&a, &b), (&b, &a)] {
            assert_eq!(conflict(&base, left, right), format!("feature.f1.{field}"));
        }
        if command == "doc.place" {
            // A y-only placement resets x. A size edit does not.
            b.program[2].params = json!({"id":"f1","y":15});
            assert_eq!(conflict(&base, &a, &b), "feature.f1.x");
            b.program[2].command = "doc.set_params".into();
            b.program[2].params = json!({"id":"f1","params":{"width":30}});
            assert_eq!(merge(&base, &a, &b).unwrap().program[1].params["x"], 20);
        }
    }
}

#[test]
fn successive_offsets_on_one_body_compose_in_program_order() {
    let edit = |id, distance| {
        Record::new(
            id,
            "doc.offset_faces",
            json!({
                "id":"f1","faces":[1],"distance":distance
            }),
        )
        .resolving("target", ["f1".into()])
    };
    let mut base = plate();
    base.push(edit("h2", 1));
    let (mut a, mut b) = (base.clone(), base.clone());
    a.program[1] = edit("h2", 2);
    b.push(edit("h3", 3));
    let result = merge(&base, &a, &b).unwrap();
    assert_eq!(&result.program[1..], &[edit("h2", 2), edit("h3", 3)]);
}

#[test]
fn constraints_share_the_same_target_inside_and_outside_a_recipe_edit() {
    let mut base = plate();
    let constraint = |segment| json!([{"kind":"horizontal","segment":segment}]);
    base.program[0].command = "doc.create_profile".into();
    base.program[0].params = json!({"points":[[0,0],[20,0],[20,10],[0,10]],"above":4,"below":4});
    base.push(Record::new(
        "h2",
        "doc.set_params",
        json!({"id":"f1","params":{"above":6},"constraints":constraint(0)}),
    ));
    let mut a = base.clone();
    a.program[1].params["constraints"] = constraint(2);
    for command in ["doc.set_params", "doc.set_constraints"] {
        let mut b = base.clone();
        let mut params = json!({"id":"f1","constraints":[]});
        if command == "doc.set_params" {
            params["params"] = json!({"above":8});
        }
        b.push(Record::new("h3", command, params));
        assert_eq!(conflict(&base, &a, &b), "feature.f1.constraints");
        if command == "doc.set_params" {
            b.program[2].params["constraints"] = json!(null);
            assert_eq!(
                merge(&base, &a, &b).unwrap().program[1].params["constraints"],
                constraint(2)
            );
        }
    }
}

#[test]
fn mate_scalar_edits_share_an_identity_with_the_declaration() {
    for (kind, field) in [
        ("distance", "value"),
        ("angle", "degrees"),
        ("revolute", "angle"),
        ("slider", "offset"),
    ] {
        let mut base = plate();
        base.push(Record::new(
            "h2",
            "doc.mate",
            json!({"id":"joint","child":{"entity":"f2"},"kind":{"kind":kind,(field):10}}),
        ));
        let (mut a, mut b) = (base.clone(), base.clone());
        a.program[1].params["kind"][field] = json!(20);
        b.push(Record::new(
            "h3",
            "doc.set_mate_value",
            json!({"id":"joint","value":30}),
        ));
        assert_eq!(conflict(&base, &a, &b), "mate.joint.value");
        assert_eq!(conflict(&base, &b, &a), "mate.joint.value");
        b.program[2].command = "doc.drag_dof".into();
        b.program[2].params = json!({"target":"f2","value":30,"commit":true});
        assert_eq!(conflict(&base, &a, &b), "mate.joint.value");
        assert_eq!(merge(&base, &base, &b).unwrap(), b);
    }
}

#[test]
fn a_recorded_deletion_cannot_hide_a_concurrent_size_change() {
    let base = plate();
    let (mut a, mut b) = (base.clone(), base.clone());
    a.program[0].params["width"] = json!(70);
    b.push(
        Record::new("h2", "doc.delete_feature", json!({"id":"f1"}))
            .resolving("deleted", ["f1".into()]),
    );
    assert_eq!(conflict(&base, &a, &b), "feature.f1.width");
    assert_eq!(merge(&base, &base, &b).unwrap(), b);
}

#[test]
fn deletion_discards_the_targets_in_place_history_and_mate_anchors() {
    let mut base = plate();
    base.push(
        Record::new(
            "h2",
            "doc.offset_faces",
            json!({"id":"f1","faces":[1],"distance":1}),
        )
        .resolving("target", ["f1".into()]),
    );
    let mut a = base.clone();
    a.program[1].params["distance"] = json!(2);
    for command in ["doc.delete_feature", "doc.delete_features"] {
        let mut b = base.clone();
        let params = if command == "doc.delete_feature" {
            json!({"id":"f1"})
        } else {
            json!({"ids":["f1"]})
        };
        b.push(Record::new("h3", command, params).resolving("deleted", ["f1".into()]));
        assert_eq!(conflict(&base, &a, &b), "feature.f1.h2.distance");
        assert_eq!(merge(&base, &base, &b).unwrap(), b);
    }
    for kind in [
        json!({"kind":"coincident"}),
        json!({"kind":"distance","value":10}),
    ] {
        base.program[1] = Record::new(
            "h2",
            "doc.mate",
            json!({"id":"joint","parent":{"entity":"f1","origin":[0,0,0]},"child":{"entity":"f2"},"kind":kind}),
        );
        let (mut a, mut b) = (base.clone(), base.clone());
        a.program[1].params["parent"]["origin"][0] = json!(5);
        b.push(Record::new("h3", "doc.remove_mate", json!({"id":"joint"})));
        assert_eq!(conflict(&base, &b, &a), "mate.joint.parent");
        assert_eq!(merge(&base, &base, &b).unwrap(), b);
    }
}

#[test]
fn a_feature_finish_is_independent_of_its_stock_and_edge_operations() {
    for command in ["doc.fillet", "doc.fillet_four"] {
        let mut base = plate();
        base.push(
            Record::new("h2", command, json!({"id":"f1","radius":1}))
                .resolving("target", ["f1".into()]),
        );
        let (mut a, mut b) = (base.clone(), base.clone());
        a.program[1].params["radius"] = json!(2);
        b.push(
            Record::new("h3", command, json!({"id":"f1","radius":3}))
                .resolving("target", ["f1".into()]),
        );
        for (left, right) in [(&a, &b), (&b, &a)] {
            assert_eq!(
                conflict(&base, left, right),
                format!("feature.f1.{command}.radius")
            );
        }
        if command == "doc.fillet" {
            b.program[2].params["edge_ids"] = json!([7]);
            let result = merge(&base, &a, &b).unwrap();
            assert_eq!(result.program[1].params["radius"], 2);
            assert_eq!(result.program[2].params["radius"], 3);
        }
    }
}

#[test]
fn independent_finish_fields_merge_but_replacement_clears_unspecified_edges() {
    let mut base = plate();
    base.push(Record::new(
        "h2",
        "doc.fillet",
        json!({"id":"f1","radius":1,"edges":[0]}),
    ));
    let (mut a, mut b) = (base.clone(), base.clone());
    a.program[1].params["radius"] = json!(2);
    b.program[1].params["edges"] = json!([1]);
    for (left, right) in [(&a, &b), (&b, &a)] {
        assert_eq!(
            merge(&base, left, right).unwrap().program[1].params,
            json!({"id":"f1","radius":2,"edges":[1]})
        );
    }
    a.push(Record::new(
        "h3",
        "doc.fillet",
        json!({"id":"f1","radius":3}),
    ));
    assert_eq!(conflict(&base, &a, &b), "feature.f1.doc.fillet.edges");
}

#[test]
fn only_rebuilding_the_assembly_replaces_free_motion() {
    for target in ["f2", "joint"] {
        let mut base = plate();
        base.push(Record::new(
            "h2",
            "doc.mate",
            json!({"id":"joint","kind":{"kind":"concentric"},"child":{"entity":"f2"}}),
        ));
        let drag = |id, z| {
            let params = json!({"target":target,"commit":true,"delta":[0,0,z]});
            Record::new(id, "doc.drag_dof", params)
        };
        base.push(drag("h3", 10));
        let (mut a, mut b) = (base.clone(), base.clone());
        a.program[2] = drag("h3", 20);
        b.push(drag("h4", 5));
        let merged = merge(&base, &a, &b).unwrap();
        assert_eq!(&merged.program[2..], &[drag("h3", 20), drag("h4", 5)]);
        for (command, params) in [
            ("doc.place", json!({"id":"f2","z":30})),
            ("doc.remove_mate", json!({"id":"joint"})),
            ("doc.set_suppressed", json!({"id":"f3","suppressed":true})),
            ("doc.place", json!({"id":"f3","x":15})),
            ("doc.set_params", json!({"id":"f3","params":{"width":22}})),
            ("doc.fillet", json!({"id":"f3","radius":1})),
        ] {
            b.program[3] = Record::new("h4", command, params);
            assert_eq!(conflict(&base, &a, &b), "motion.f2.h3.delta", "{command}");
        }
        for (command, params) in [
            ("doc.set_suppressed", json!({"id":"f3","suppressed":false})),
            ("doc.set_hidden", json!({"id":"f3","hidden":true})),
        ] {
            b.program[3] = Record::new("h4", command, params);
            assert_eq!(merge(&base, &a, &b).unwrap().program[2], a.program[2]);
        }
    }
}
