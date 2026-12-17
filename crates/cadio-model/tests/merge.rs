#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use cadio_model::{Document, DocumentId, Record, SourceLocation, Unit, merge::merge};
use serde_json::{Value, json};

#[track_caller]
fn conflict(base: &Document, left: &Document, right: &Document) -> String {
    let target = |a, b| merge(base, a, b).expect_err("expected a conflict").target;
    let key = target(left, right);
    assert_eq!(key, target(right, left));
    key
}

fn branches(base: Document) -> (Document, Document, Document) {
    (base.clone(), base.clone(), base)
}

fn plate() -> Document {
    let id = DocumentId::new("motor").expect("valid plate identity");
    let mut doc = Document::new(id, "Plate", Unit::Millimetre);
    let body = json!({"width":60,"height":36,"above":4,"below":4});
    doc.push(Record::new("h1", "doc.create_body", body).resolving("created", ["f1".into()]));
    doc
}

#[test]
fn dimensions_merge_by_feature_across_source_and_inspector_edits() {
    let (base, mut a, mut b) = branches(plate());
    a.program[0].params["width"] = json!(70);
    b.program[0].params["height"] = json!(40);
    let result = merge(&base, &a, &b).unwrap();
    let expected = json!({"width":70,"height":40,"above":4,"below":4});
    assert_eq!(result.program[0].params, expected);
    assert_eq!(result, merge(&base, &b, &a).unwrap());
    assert_eq!(merge(&base, &a, &a).unwrap(), a);
    assert_eq!(Document::parse(&result.to_text()).unwrap(), result);
    b.program[0].params["width"] = json!(72);
    assert_eq!(conflict(&base, &a, &b), "h1.width");
    b.program.clear();
    assert_eq!(conflict(&base, &a, &b), "h1");
    let mut b = base.clone();
    b.push(inspect("h2", json!({"width":65})));
    assert_eq!(conflict(&base, &a, &b), "feature.f1.width");
    b.program[1].params["params"] = json!({"height":40});
    let doc = merge(&base, &a, &b).unwrap();
    assert_eq!(doc.program[0].params["width"], 70);
    assert_eq!(doc.program[1].params["params"]["height"], 40);
    b.bindings.insert("h1.width".into(), "80".into());
    assert_eq!(conflict(&base, &a, &b), "h1.width");
}

#[test]
fn interactive_parameter_changes_share_a_target_but_new_features_cannot_share_an_id() {
    let (base, mut a, mut b) = branches(plate());
    a.push(inspect("h2", json!({"width":70})));
    b.push(inspect("h2", json!({"height":40})));
    let result = merge(&base, &a, &b).unwrap();
    let params = json!({"width":70,"height":40});
    assert_eq!(result.program[1].params["params"], params);
    b.program[1].params["params"]["width"] = json!(72);
    assert_eq!(conflict(&base, &a, &b), "h2.params.width");
    b.program[1].params["id"] = json!("f2");
    assert_eq!(conflict(&base, &a, &b), "h2");
    a.program[1].command = "doc.create_body".into();
    b.program[1].command = "doc.create_body".into();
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

fn configured_plate() -> Document {
    let mut base = plate();
    base.parameters.insert("span".into(), "60".into());
    base.bindings.insert("h1.width".into(), "span".into());
    let mut wide = cadio_model::Configuration::default();
    wide.parameters.insert("span".into(), 70.);
    base.configurations.insert("wide".into(), wide);
    base
}

#[test]
fn a_configuration_switch_and_a_default_edit_share_the_same_bound_values() {
    let mut base = configured_plate();
    base.program[0].params["points"] = json!([[0, 0], [30, 4]]);
    base.bindings
        .insert("h1.points[1][0]".into(), "span / 2".into());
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
    base.push(inspect("h2", json!({"width":60})));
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
    let (mut a, mut b) = (base.clone(), base.clone());
    a.bindings.insert("h2.params.width".into(), "65".into());
    b.push(inspect("h3", json!({"width":70})));
    assert_eq!(conflict(&base, &a, &b), "feature.f1.width");
}

fn edit(id: &str, cmd: &str, mut params: Value) -> Record {
    params["id"] = json!("f1");
    Record::new(id, cmd, params).resolving("target", ["f1".into()])
}

fn inspect(id: &str, params: Value) -> Record {
    edit(id, "doc.set_params", json!({"params":params}))
}

#[test]
fn an_override_cannot_hide_a_change_to_a_named_dimension_input() {
    let mut base = plate();
    base.parameters.insert("pitch".into(), "30".into());
    base.parameters.insert("span".into(), "pitch * 2".into());
    base.bindings.insert("h1.width".into(), "span".into());
    let (mut a, mut b) = (base.clone(), base.clone());
    b.push(inspect("h2", json!({"width":70})));
    a.parameters.insert("span".into(), "65".into());
    assert_eq!(conflict(&base, &a, &b), "feature.f1.width");
    a = base.clone();
    a.parameters.insert("pitch".into(), "32".into());
    assert_eq!(conflict(&base, &b, &a), "feature.f1.width");
    b.program[1].params["params"] = json!({"height":40});
    let result = merge(&base, &a, &b).unwrap();
    assert_eq!(result.program[0].params["width"], 64.);
    b = base.clone();
    b.parameters.insert("span".into(), "70".into());
    assert_eq!(conflict(&base, &a, &b), "feature.f1.width");
    // Disconnecting and editing the input together is one author's decision.
    b.parameters.insert("pitch".into(), "35".into());
    let result = merge(&base, &b, &base).unwrap();
    assert_eq!(result.program[0].params["width"], 70.);
}

#[test]
fn an_inactive_override_is_protected_but_a_retained_dependency_can_merge() {
    let (base, mut a, mut b) = branches(configured_plate());
    let wide = a.configurations.get_mut("wide").unwrap();
    wide.parameters.insert("span".into(), 72.);
    b.push(inspect("h2", json!({"width":75})));
    assert_eq!(conflict(&base, &a, &b), "feature.f1.width");
    b.bindings
        .insert("h2.params.width".into(), "span + 5".into());
    let mut result = merge(&base, &a, &b).unwrap();
    result.active_configuration = Some("wide".into());
    result.resolve_bindings().unwrap();
    assert_eq!(result.program[1].params["params"]["width"], 77.);
}

#[test]
fn inspector_replacements_cannot_hide_a_profile_edit_or_a_bound_coordinate() {
    let (mut base, mut a, mut b) = branches(profile());
    let points = json!([[0, 0], [25, 0], [20, 10], [0, 10]]);
    let replacement = inspect("h2", json!({"points":points}));
    let fixed = json!([{"kind":"fixed","vertex":2,"x":30,"y":10}]);
    let solve = edit("h2", "doc.set_constraints", json!({"constraints":fixed}));
    let mut update = inspect("h2", json!({"above":6}));
    update.params["constraints"] = fixed;
    b.push(replacement.clone());
    a.program[0].params["points"][2][0] = json!(24);
    for op in [solve, update, replacement] {
        b.program[1] = op;
        assert_eq!(conflict(&base, &a, &b), "feature.f1.points");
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
    let toggle = json!([true, false, true]);
    for (command, field, values) in [
        ("doc.place", "x", json!([10, 20, 30])),
        ("doc.rename_feature", "name", json!(["A", "B", "C"])),
        ("doc.set_hidden", "hidden", toggle.clone()),
        ("doc.set_suppressed", "suppressed", toggle),
    ] {
        let write = |id, i: usize| edit(id, command, json!({(field):values[i]}));
        let mut base = plate();
        base.push(write("h2", 0).at(SourceLocation::new("mount.rs", 2)));
        let (mut a, mut b) = (base.clone(), base.clone());
        a.program[1].params[field] = values[1].clone();
        b.push(write("h3", 2));
        assert_eq!(conflict(&base, &a, &b), format!("feature.f1.{field}"));
        if command == "doc.place" {
            b.program[2].params["id"] = json!("h2");
            assert_eq!(conflict(&base, &a, &b), "feature.f1.x");
            b.program[2] = b.program[2].clone().resolving("target", ["h2".into()]);
            assert_eq!(conflict(&base, &a, &b), "feature.f1.x");
            b.program[2] = edit("h3", "doc.place", json!({"y":15}));
            assert_eq!(conflict(&base, &a, &b), "feature.f1.x");
            b.program[2] = inspect("h3", json!({"width":30}));
            assert_eq!(merge(&base, &a, &b).unwrap().program[1].params["x"], 20);
        }
        let offset = json!({"faces":[1],"distance":1,"name":"C"});
        let create = |cmd, p| Record::new("h3", cmd, p).resolving("created", ["f3".into()]);
        b.program[2] = match field {
            "name" => edit("h3", "doc.offset_faces", offset),
            "hidden" => create("doc.occurrence", json!({"definition":"f1"})),
            "suppressed" => create("doc.boolean", json!({"a":"f1","b":"f2"})),
            _ => continue,
        };
        assert_eq!(conflict(&base, &a, &b), format!("feature.f1.{field}"));
        if field == "hidden" {
            let rename = json!({"id":"f3","name":"A"});
            b.push(Record::new("h4", "doc.rename_feature", rename));
            let (base, mut a, mut b) = branches(b);
            a.program[3].params["name"] = json!("B");
            let update = json!({"id":"f3","params":{"quantity":2}});
            b.push(Record::new("h5", "doc.set_params", update));
            assert_eq!(conflict(&base, &a, &b), "feature.f3.name");
        }
    }
}

#[test]
fn drawing_replacements_use_document_and_sheet_identity() {
    let title = |id, rev: &str| Record::new(id, "doc.set_title_block", json!({"revision":rev}));
    let mut base = plate();
    let cmd = "doc.create_drawing_sheet";
    let sheet = |id, scale| Record::new(id, cmd, json!({"name":"S","scale":scale}));
    base.push(title("h2", "A")).push(sheet("h3", 1));
    let (mut a, mut b) = (base.clone(), base.clone());
    a.program[1] = title("h2", "B");
    a.program[2] = sheet("h3", 2);
    b.push(title("h4", "C"));
    assert_eq!(conflict(&base, &a, &b), "document.title_block.revision");
    b.program[3] = sheet("h4", 3);
    assert_eq!(conflict(&base, &a, &b), "sheet.\"S\".scale");
}

#[test]
fn constraint_edits_preserve_omitted_fields() {
    let mut base = profile();
    let constraint = |segment| json!([{"kind":"horizontal","segment":segment}]);
    let params = json!({"params":{"above":6},"constraints":constraint(0)});
    base.push(edit("h2", "doc.set_params", params));
    let (mut a, mut b) = (base.clone(), base.clone());
    a.program[1].params["constraints"] = constraint(2);
    b.push(edit("h3", "doc.set_constraints", json!({"constraints":[]})));
    assert_eq!(conflict(&base, &a, &b), "feature.f1.constraints");
    b.program[2] = inspect("h3", json!({"above":8}));
    b.program[2].params["constraints"] = json!([]);
    assert_eq!(conflict(&base, &a, &b), "feature.f1.constraints");
    b.program[2].params["constraints"] = json!(null);
    assert_eq!(merge(&base, &a, &b).unwrap().program[1], a.program[1]);
}

fn joint(kind: Value) -> Record {
    let params = json!({"id":"joint","parent":{"entity":"f1","origin":[0,0,0]},"child":{"entity":"f2"},"kind":kind});
    Record::new("h2", "doc.mate", params)
}

#[test]
fn mate_scalar_edits_share_an_identity_with_the_declaration() {
    let linear = [("distance", "value"), ("slider", "offset")];
    let angular = [("angle", "degrees"), ("revolute", "angle")];
    for (kind, field) in linear.into_iter().chain(angular) {
        let mut base = plate();
        base.push(joint(json!({"kind":kind,(field):10})));
        let (mut a, mut b) = (base.clone(), base.clone());
        a.program[1].params["kind"][field] = json!(20);
        let params = json!({"id":"joint","value":30});
        b.push(Record::new("h3", "doc.set_mate_value", params));
        assert_eq!(conflict(&base, &a, &b), "mate.joint.value");
        b.program[2].command = "doc.drag_dof".into();
        b.program[2].params = json!({"target":"f2","value":30,"commit":true});
        assert_eq!(conflict(&base, &a, &b), "mate.joint.value");
        assert_eq!(merge(&base, &base, &b).unwrap(), b);
    }
}

#[test]
fn offsets_compose_but_deletion_retires_edits_and_mate_anchors() {
    let mut base = plate();
    let cmd = "doc.offset_faces";
    let offset = |id, d: i32| edit(id, cmd, json!({"faces":[1],"distance":d}));
    base.push(offset("h2", 1));
    let (mut a, mut b) = (base.clone(), base.clone());
    a.program[1] = offset("h2", 2);
    b.push(offset("h3", 3));
    let result = merge(&base, &a, &b).unwrap();
    assert_eq!(&result.program[1..], &[offset("h2", 2), offset("h3", 3)]);
    for (command, params) in [
        ("doc.delete_feature", json!({"id":"f1"})),
        ("doc.delete_features", json!({"ids":["f1"]})),
    ] {
        let mut b = base.clone();
        b.push(Record::new("h3", command, params).resolving("deleted", ["f1".into()]));
        assert_eq!(conflict(&base, &a, &b), "feature.f1.h2.distance");
        let mut wider = base.clone();
        wider.program[0].params["width"] = json!(70);
        assert_eq!(conflict(&base, &wider, &b), "feature.f1.width");
        assert_eq!(merge(&base, &base, &b).unwrap(), b);
    }
    let distance = json!({"kind":"distance","value":10});
    for kind in [json!({"kind":"coincident"}), distance] {
        base.program[1] = joint(kind);
        let (mut a, mut b) = (base.clone(), base.clone());
        a.program[1].params["parent"]["origin"][0] = json!(5);
        b.push(Record::new("h3", "doc.remove_mate", json!({"id":"joint"})));
        assert_eq!(conflict(&base, &b, &a), "mate.joint.parent");
        assert_eq!(merge(&base, &base, &b).unwrap(), b);
    }
}

#[test]
fn machining_radii_belong_to_the_recipe_and_finish_radii_to_the_finish() {
    let machining = ["doc.cut_hole", "doc.union_rod"];
    let finishes = ["doc.fillet", "doc.fillet_four"];
    for cmd in finishes.into_iter().chain(machining) {
        let mut base = plate();
        base.push(edit("h2", cmd, json!({"radius":1})));
        let (mut a, mut b) = (base.clone(), base.clone());
        a.program[1].params["radius"] = json!(2);
        if machining.contains(&cmd) {
            b.push(inspect("h3", json!({"radius":3})));
            assert_eq!(conflict(&base, &a, &b), "feature.f1.radius");
            continue;
        }
        b.push(edit("h3", cmd, json!({"radius":3})));
        assert_eq!(conflict(&base, &a, &b), format!("feature.f1.{cmd}.radius"));
        if cmd == "doc.fillet_four" {
            continue;
        }
        let selector = json!({"kind":"vertical"});
        for (key, value) in [("edge_ids", json!([7])), ("selector", selector)] {
            b.program[2] = edit("h3", cmd, json!({"radius":3,(key):value}));
            let result = merge(&base, &a, &b).unwrap();
            assert_eq!(result.program[1].params["radius"], 2);
            assert_eq!(result.program[2].params["radius"], 3);
        }
        for doc in [&mut base, &mut a] {
            doc.program[1].params["edges"] = json!([0]);
        }
        let mut b = base.clone();
        b.program[1].params["edges"] = json!([1]);
        let result = merge(&base, &a, &b).unwrap();
        assert_eq!(result, merge(&base, &b, &a).unwrap());
        let expected = json!({"id":"f1","radius":2,"edges":[1]});
        assert_eq!(result.program[1].params, expected);
        a.push(edit("h3", cmd, json!({"radius":3})));
        assert_eq!(conflict(&base, &a, &b), "feature.f1.doc.fillet.edges");
    }
}

#[test]
fn only_rebuilding_the_assembly_replaces_free_motion() {
    for target in ["f2", "joint"] {
        let mut base = plate();
        base.push(joint(json!({"kind":"concentric"})));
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

fn profile() -> Document {
    let mut base = plate();
    base.program[0].command = "doc.create_profile".into();
    base.program[0].params = json!({"points":[[0,0],[20,0],[20,10],[0,10]],"above":4,"below":4});
    base
}

#[test]
fn arcs_are_replaced_by_outline_segment() {
    let mut base = profile();
    let arc = |id, y: i32| {
        let params = json!({"from":[0,0],"to":[20,0],"through":[10,y]});
        edit(id, "doc.set_arc", params)
    };
    base.push(arc("h2", -2));
    let (mut a, mut b) = (base.clone(), base.clone());
    a.program[1] = arc("h2", -3);
    b.push(arc("h3", -5));
    assert_eq!(conflict(&base, &a, &b), "feature.f1.arcs.0");
    b.program[2] = inspect("h3", json!({"arcs":[]}));
    assert_eq!(conflict(&base, &b, &a), "feature.f1.arcs.0");
    let other = json!({"from":[20,10],"to":[0,10],"through":[10,12]});
    b.program[2] = edit("h3", "doc.set_arc", other);
    let merged = merge(&base, &a, &b).unwrap();
    assert_eq!(&merged.program[1..], &[arc("h2", -3), b.program[2].clone()]);

    let mut base = profile();
    base.program[0].params["arcs"] = json!([{"after":0,"through":[10,-2]}]);
    let (mut a, mut b) = (base.clone(), base.clone());
    a.program[0].params["arcs"][0]["through"][1] = json!(-3);
    b.push(arc("h2", -5));
    assert_eq!(conflict(&base, &a, &b), "feature.f1.arcs.0");
}

#[test]
fn dimensions_own_their_driven_vertices_until_the_outline_is_replaced() {
    let (base, mut other, mut driven) = branches(profile());
    let params = json!({"segment":0,"kind":"length","value":20});
    driven.push(edit("h2", "doc.dimension", params));
    other.program[0].params["points"][1][0] = json!(25);
    assert_eq!(conflict(&base, &other, &driven), "feature.f1.points.1");
    other.program[0].params["points"] = json!([[0, 0], [20, 0], [25, 10], [0, 10]]);
    let result = merge(&base, &other, &driven).unwrap();
    assert_eq!(result.program[0], other.program[0]);
    let (base, mut a, mut b) = branches(driven);
    a.program[1].params["value"] = json!(25);
    let outline = json!({"points":[[0,0],[30,0],[30,10],[0,10]]});
    b.push(inspect("h3", outline));
    assert_eq!(conflict(&base, &a, &b), "feature.f1.dimensions.0.value");
    b.program[2] = inspect("h3", json!({"above":6}));
    assert_eq!(merge(&base, &a, &b).unwrap().program[1], a.program[1]);
    b.program[2].params["constraints"] = json!([{"kind":"fixed","vertex":1,"x":30,"y":0}]);
    assert_eq!(conflict(&base, &a, &b), "feature.f1.dimensions.0.value");
}

#[test]
fn machining_and_inspector_edits_share_the_effective_plate_dimensions() {
    for cmd in ["doc.cut_hole", "doc.union_rod"] {
        for explicit in [true, false] {
            let mut doc = plate();
            let mut params = json!({"radius":2});
            if explicit {
                params["id"] = json!("f1");
            }
            doc.push(Record::new("h2", cmd, params));
            let (base, mut left, mut right) = branches(doc);
            left.program[1].params["radius"] = json!(3);
            right.push(inspect("h3", json!({"radius":4})));
            assert_eq!(conflict(&base, &left, &right), "feature.f1.radius");
            right.program[2] = inspect("h3", json!({"width":65}));
            let mut expected = left.clone();
            expected.push(right.program[2].clone());
            assert_eq!(merge(&base, &left, &right).unwrap(), expected);
            assert_eq!(merge(&base, &right, &left).unwrap(), expected);
        }
    }
}

#[test]
fn an_implicit_plate_edit_tracks_the_last_live_body_and_its_expression() {
    let mut doc = plate();
    doc.push(
        Record::new("h2", "doc.create_body", json!({"width":45}))
            .resolving("created", ["f2".into()]),
    );
    doc.push(Record::new("h3", "doc.cut_hole", json!({"radius":2})));
    doc.parameters.insert("bore".into(), "2".into());
    doc.bindings.insert("h3.radius".into(), "bore".into());
    let (base, mut left, mut right) = branches(doc);
    left.parameters.insert("bore".into(), "3".into());
    right.push(inspect("h4", json!({"radius":4})));
    let mut different = right.clone();
    different.program[3].params["params"] = json!({"width":50});
    assert!(merge(&base, &left, &different).is_ok());
    right.program[3] = Record::new(
        "h4",
        "doc.set_params",
        json!({"id":"f2","params":{"radius":4}}),
    );
    assert_eq!(conflict(&base, &left, &right), "feature.f2.radius");
}

#[test]
fn a_change_in_dynamic_target_cannot_move_an_independent_radius_edit() {
    let mut doc = plate();
    doc.push(Record::new("h2", "doc.union_rod", json!({"radius":2})));
    let (base, mut left, mut right) = branches(doc);
    left.program[1].params["radius"] = json!(3);
    right.program.insert(
        1,
        Record::new("h3", "doc.create_body", json!({"width":48}))
            .resolving("created", ["f2".into()]),
    );
    assert_eq!(conflict(&base, &left, &right), "feature.f1.radius");
}

#[test]
fn unresolved_or_contradictory_recipe_targets_are_conflicts() {
    let mut doc = plate();
    doc.push(Record::new("h2", "doc.create_body", json!({"width":45})));
    doc.push(Record::new("h3", "doc.cut_hole", json!({"radius":2})));
    assert_eq!(conflict(&doc, &doc, &doc), "h3");
    doc.program[1]
        .resolved
        .insert("created".into(), vec!["f2".into()]);
    doc.program[2] = inspect("h3", json!({"width":55})).resolving("target", ["f2".into()]);
    assert_eq!(conflict(&doc, &doc, &doc), "h3");
    doc.program[2] = Record::new("h3", "doc.delete_feature", json!({"id":"f2"}));
    doc.push(Record::new("h4", "doc.cut_hole", json!({"radius":2})));
    let (base, mut left, mut right) = branches(doc);
    left.program[3].params["radius"] = json!(3);
    right.push(inspect("h5", json!({"radius":4})));
    assert_eq!(conflict(&base, &left, &right), "feature.f1.radius");
}

#[test]
fn an_implicit_edit_survives_deletions_and_document_metadata() {
    for record in [
        Record::new("h3", "doc.delete_features", json!({"ids":["f2"]})),
        Record::new("h3", "doc.delete_feature", json!({"id":"f2"})),
        Record::new("h3", "doc.set_title_block", json!({"title":"Plate"})),
        Record::new("h3", "doc.create_drawing_sheet", json!({"name":"Front"})),
    ] {
        let mut doc = plate();
        let delete = record.command.starts_with("doc.delete");
        if delete {
            doc.push(
                Record::new("h2", "doc.create_body", json!({"width":45}))
                    .resolving("created", ["f2".into()]),
            );
        }
        doc.push(record);
        doc.push(Record::new("h4", "doc.cut_hole", json!({"radius":2})));
        assert_eq!(merge(&doc, &doc, &doc).unwrap(), doc);
        let (base, mut left, mut right) = branches(doc);
        left.program.last_mut().unwrap().params["radius"] = json!(3);
        right.push(inspect("h5", json!({"radius":4})));
        assert_eq!(conflict(&base, &left, &right), "feature.f1.radius");
    }
}
