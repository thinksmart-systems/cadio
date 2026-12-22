use super::answer;
use cadio_app::session::driver::Driver;
use serde_json::json;

#[test]
fn the_open_document_is_compared_with_a_saved_one_by_identity() {
    // The identity half of version review: save a version, change one number, and read
    // back which record changed, in which parameter, from what to what.

    let mut driver = Driver::new();
    let built = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":40.0,"height":20.0,"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(built["ok"], json!(true), "{built}");
    let target = std::env::temp_dir().join(format!("cadio-compare-{}.cadio", std::process::id()));
    let saved = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.save","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(saved["ok"], json!(true), "{saved}");

    let unchanged = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(unchanged["ok"], json!(true), "{unchanged}");
    assert_eq!(unchanged["result"]["unchanged"], json!(true), "{unchanged}");
    assert_eq!(unchanged["result"]["changed"], json!([]), "{unchanged}");

    let edited = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"width":50.0}}}"#,
    );
    assert_eq!(edited["ok"], json!(true), "{edited}");

    let compared = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(compared["ok"], json!(true), "{compared}");
    assert_eq!(compared["result"]["unchanged"], json!(false), "{compared}");
    let changed = compared["result"]["changed"]
        .as_array()
        .expect("a list of changes");
    assert_eq!(changed.len(), 1, "{compared}");
    assert_eq!(changed[0]["id"], json!("f1"), "{compared}");
    assert_eq!(changed[0]["parameter"], json!("width"), "{compared}");
    assert_eq!(changed[0]["before"], json!(40.0), "{compared}");
    assert_eq!(changed[0]["after"], json!(50.0), "{compared}");

    // The two added strips each measure 5 × 20 × 10.
    let volumes = compared["result"]["volumes"]
        .as_array()
        .expect("a volume list");
    assert_eq!(volumes.len(), 1, "{compared}");
    assert!(volumes[0]["refusal"].is_null(), "{compared}");
    assert_eq!(volumes[0]["resolution"], json!(0.0));
    assert_eq!(volumes[0]["uncertainty"], json!(0.0));
    assert_eq!(volumes[0]["removed"], json!(0.0));
    assert!((volumes[0]["added"].as_f64().expect("added volume") - 2000.).abs() < 1e-9);

    // A feature the saved version has never seen is reported as added, not as a change.
    let second = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":10.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(second["ok"], json!(true), "{second}");
    let grown = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(grown["ok"], json!(true), "{grown}");
    assert_eq!(grown["result"]["added"], json!(["f2"]), "{grown}");
    assert_eq!(grown["result"]["unchanged"], json!(false), "{grown}");

    let _ = std::fs::remove_file(&target);
}

#[test]
fn comparing_documents_in_different_units_is_refused_not_converted() {
    // 25 mm and 25 in are the same digits and different parts. A comparison that converted
    // silently would produce a number nothing else in the document agrees with.

    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":40.0,"height":20.0,"below":5.0,"above":5.0}}"#,
    );
    let target = std::env::temp_dir().join(format!("cadio-units-{}.cadio", std::process::id()));
    let saved = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.save","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(saved["ok"], json!(true), "{saved}");

    let fresh = answer(
        &mut driver,
        r#"{"id":"doc.new","params":{"unit":"in","discard":true}}"#,
    );
    assert_eq!(fresh["ok"], json!(true), "{fresh}");

    let compared = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(compared["ok"], json!(false), "{compared}");
    let message = compared["error"]["message"]
        .as_str()
        .expect("a refusal in words");
    assert!(message.contains("mm"), "{message}");
    assert!(message.contains("in"), "{message}");
    assert!(message.contains("not"), "{message}");

    let _ = std::fs::remove_file(&target);
}

#[test]
fn a_part_placed_three_times_is_one_bill_line() {
    // The bill of materials is read from the structure: three occurrences of one part are
    // one line with a quantity of three, not three lines a person has to add up.

    let mut driver = Driver::new();
    let built = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(built["ok"], json!(true), "{built}");

    for (index, x) in [40.0, 80.0, 120.0].into_iter().enumerate() {
        let placed = answer(
            &mut driver,
            &format!(
                r#"{{"id":"doc.occurrence","params":{{"definition":"f1","x":{x},"quantity":1}}}}"#
            ),
        );
        assert_eq!(placed["ok"], json!(true), "occurrence {index}: {placed}");
        // The occurrence shows the part, so it carries the part's volume.
        let volume = placed["result"]["volume"].as_f64().expect("a volume");
        assert!((volume - 2000.0).abs() < 1e-9, "{placed}");
    }

    let bill = answer(&mut driver, r#"{"id":"observe.bom","params":{}}"#);
    assert_eq!(bill["ok"], json!(true), "{bill}");
    let rows = bill["result"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "three places, one part, one line: {bill}");
    assert_eq!(rows[0]["definition"], json!("f1"), "{bill}");
    assert_eq!(rows[0]["quantity"], json!(3), "{bill}");
    assert_eq!(rows[0]["unit"], json!("mm"), "{bill}");
    let volume = rows[0]["volume"].as_f64().expect("a total");
    assert!((volume - 6000.0).abs() < 1e-9, "three of 2000: {volume}");
}

#[test]
fn editing_the_part_changes_the_bill_without_touching_the_bill() {
    // The rung's real test: a bill of materials computed from the structure changes when
    // the part changes, and nothing in the bill was edited.

    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let placed = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","x":40.0,"quantity":3}}"#,
    );
    assert_eq!(placed["ok"], json!(true), "{placed}");
    let before = answer(&mut driver, r#"{"id":"observe.bom","params":{}}"#);
    let volume = before["result"][0]["volume"].as_f64().expect("a total");
    assert!((volume - 6000.0).abs() < 1e-9, "{before}");

    // Doubling the part's width doubles what the document holds.
    let edited = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"width":40.0}}}"#,
    );
    assert_eq!(edited["ok"], json!(true), "{edited}");

    let after = answer(&mut driver, r#"{"id":"observe.bom","params":{}}"#);
    let volume = after["result"][0]["volume"].as_f64().expect("a total");
    assert!(
        (volume - 12000.0).abs() < 1e-9,
        "three of 4000, with no bill edited: {after}"
    );
    assert_eq!(after["result"][0]["quantity"], json!(3), "{after}");
}

#[test]
fn an_occurrence_refuses_what_it_cannot_state() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );

    let zero = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","quantity":0}}"#,
    );
    assert_eq!(zero["ok"], json!(false), "{zero}");
    assert!(
        zero["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("quantity"),
        "{zero}"
    );

    let unknown = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f9","quantity":1}}"#,
    );
    assert_eq!(unknown["ok"], json!(false), "{unknown}");
    assert!(
        unknown["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("no definition"),
        "{unknown}"
    );

    let inches = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","quantity":1,"unit":"in"}}"#,
    );
    assert_eq!(inches["ok"], json!(false), "{inches}");
    let message = inches["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("in"), "{inches}");
    assert!(message.contains("mm"), "{inches}");

    let placed = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","x":40.0,"quantity":1}}"#,
    );
    assert_eq!(placed["ok"], json!(true), "{placed}");
    let removal = answer(
        &mut driver,
        r#"{"id":"doc.delete_features","params":{"ids":["f1"]}}"#,
    );
    assert_eq!(removal["ok"], json!(false), "{removal}");
    assert!(
        removal["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("used by occurrence"),
        "{removal}"
    );
}

#[test]
fn a_radius_increase_reports_the_exact_annulus_and_no_removed_material() {
    let mut driver = Driver::new();
    let built = answer(
        &mut driver,
        r#"{"id":"doc.create_cylinder","params":{"radius":5.0,"height":10.0}}"#,
    );
    assert_eq!(built["ok"], json!(true), "{built}");
    let target = std::env::temp_dir().join(format!("cadio-cyl-{}.cadio", std::process::id()));
    let saved = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.save","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(saved["ok"], json!(true), "{saved}");
    let edited = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"radius":6.0}}}"#,
    );
    assert_eq!(edited["ok"], json!(true), "{edited}");

    let compared = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(compared["ok"], json!(true), "{compared}");
    let volumes = compared["result"]["volumes"].as_array().expect("a list");
    assert_eq!(volumes.len(), 1, "{compared}");
    // Both the annulus and its empty reverse difference are known without sampling.
    let change = &volumes[0];
    assert!(change["refusal"].is_null(), "{compared}");
    assert_eq!(change["resolution"], json!(0.0), "{compared}");
    assert_eq!(change["uncertainty"], json!(0.0));
    assert_eq!(change["removed"], json!(0.0));
    let annulus = 10. * (36. - 25.) * std::f64::consts::PI;
    assert!((change["added"].as_f64().unwrap() - annulus).abs() < 1e-8);

    let _ = std::fs::remove_file(&target);
}

#[test]
fn a_version_that_grew_reports_the_material_it_gained() {
    // A diamond scaled about its own centre shares no boundary with its previous version, so
    // the outline boolean answers and the comparison reports the added volume exactly. The
    // rectangles above cannot: their edges lie on the same lines. Both readings are honest,
    // and which one a person gets is decided by the geometry, not by a fallback.

    let mut driver = Driver::new();
    let built = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,10.0],[10.0,0.0],[20.0,10.0],[10.0,20.0]],"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(built["ok"], json!(true), "{built}");
    // A diamond with 20 mm diagonals is 200 mm², ten deep: 2000 mm³.
    let volume = built["result"]["volume"].as_f64().expect("a volume");
    assert!((volume - 2000.0).abs() < 1e-9, "{built}");

    let target = std::env::temp_dir().join(format!("cadio-grown-{}.cadio", std::process::id()));
    let saved = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.save","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(saved["ok"], json!(true), "{saved}");

    // 1.5× in both directions: area 450 against 200, so 250 mm² × 10 mm = 2500 mm³ gained.
    let scaled = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f1","params":{"width":30.0,"height":30.0}}}"#,
    );
    assert_eq!(scaled["ok"], json!(true), "{scaled}");

    let compared = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.compare","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(compared["ok"], json!(true), "{compared}");
    let volumes = compared["result"]["volumes"].as_array().expect("a list");
    assert_eq!(volumes.len(), 1, "{compared}");
    assert_eq!(volumes[0]["refusal"], json!(null), "{compared}");
    let added = volumes[0]["added"].as_f64().expect("added");
    let removed = volumes[0]["removed"].as_f64().expect("removed");
    assert!((added - 2500.0).abs() < 1e-9, "added {added}");
    assert!(removed.abs() < 1e-9, "removed {removed}");
    assert_eq!(volumes[0]["unit"], json!("mm"), "{compared}");

    let _ = std::fs::remove_file(&target);
}

#[test]
fn a_body_leaves_the_application_as_step_and_comes_back_exact() {
    // The export is only worth having if the file states the same solid: the test reads the
    // file back through the same reader a person would and compares the measurements.

    let mut driver = Driver::new();
    let built = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(built["ok"], json!(true), "{built}");
    let source = cadio_kernel::mass::volume(
        driver.session().features()[0]
            .body
            .as_ref()
            .expect("a body")
            .as_ref(),
    );

    let target = std::env::temp_dir().join(format!("cadio-step-{}.step", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");
    assert_eq!(written["result"]["faces"], json!(6), "{written}");
    assert_eq!(written["result"]["id"], json!("f1"), "{written}");

    let (back, unit) = cadio_exchange::read_step(&target).expect("the file reads back");
    assert_eq!(unit, cadio_model::Unit::Millimetre);
    let volume = cadio_kernel::mass::volume(&back);
    assert!(
        (volume - source).abs() < 1e-9,
        "the file states 2000 mm3: {volume} against {source}"
    );
    assert!(
        cadio_kernel::validate::validate(&back).is_ok(),
        "a closed solid"
    );
    let _ = std::fs::remove_file(&target);

    // Without a path and without a saved document there is nowhere honest to write.
    let nowhere = answer(&mut driver, r#"{"id":"doc.export_step","params":{}}"#);
    assert_eq!(nowhere["ok"], json!(false), "{nowhere}");
    assert!(
        nowhere["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("save the document first"),
        "{nowhere}"
    );
}

#[test]
fn a_body_leaves_as_binary_stl_with_the_same_triangles() {
    let mut driver = Driver::new();
    let built = answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    assert_eq!(built["ok"], json!(true), "{built}");

    let target = std::env::temp_dir().join(format!("cadio-bin-{}.stl", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_stl","params":{{"path":{},"binary":true}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");
    assert_eq!(written["result"]["format"], json!("binary"), "{written}");
    assert_eq!(written["result"]["triangles"], json!(12), "{written}");

    let (triangles, unit) = cadio_exchange::read_binary(&target).expect("the file reads back");
    assert_eq!(unit, "mm");
    assert_eq!(triangles.len(), 12);
    assert!(cadio_kernel::is_closed(&triangles), "a closed surface");
    let mesh = cadio_kernel::mesh_volume(&triangles);
    assert!((mesh - 2000.0).abs() < 1e-3, "the box's volume: {mesh}");
    let _ = std::fs::remove_file(&target);

    // The ASCII form is still what an unasked export writes.
    let ascii = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_stl","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(ascii["ok"], json!(true), "{ascii}");
    assert_eq!(ascii["result"]["format"], json!("ascii"), "{ascii}");
    let text = std::fs::read_to_string(&target).expect("the file is there");
    assert!(text.starts_with("solid cadio mm"), "{}", &text[..20]);
    let _ = std::fs::remove_file(&target);
}

#[test]
fn a_cylinder_is_cut_out_of_a_plate_through_the_command_surface() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let tool = answer(
        &mut driver,
        r#"{"id":"doc.create_cylinder","params":{"radius":2.0,"height":20.0}}"#,
    );
    assert_eq!(tool["ok"], json!(true), "{tool}");
    driver.call("doc.place", json!({"id":"f2","x":0})).unwrap();
    let cut = answer(
        &mut driver,
        r#"{"id":"doc.cut","params":{"target":"f1","tool":"f2"}}"#,
    );
    assert_eq!(cut["ok"], json!(true), "{cut}");
    assert_eq!(cut["result"]["faces"], json!(7), "{cut}");
    let expected = 2000.0 - std::f64::consts::PI * 4.0 * 10.0;
    let volume = cut["result"]["volume"].as_f64().expect("a volume");
    assert!(
        (volume - expected).abs() < 1e-9,
        "the plate less the bore: {volume} against {expected}"
    );

    // Both sources are still there, suppressed, and one undo puts the model back.
    let sources: Vec<bool> = driver
        .session()
        .features()
        .iter()
        .take(2)
        .map(|feature| feature.suppressed)
        .collect();
    assert_eq!(sources, vec![true, true], "the sources are suppressed");
    let undone = answer(&mut driver, r#"{"id":"doc.undo","params":{}}"#);
    assert_eq!(undone["ok"], json!(true), "{undone}");
    let alive: Vec<bool> = driver
        .session()
        .features()
        .iter()
        .take(2)
        .map(|feature| feature.suppressed)
        .collect();
    assert_eq!(alive, vec![false, false], "one undo restores both");
}

#[test]
fn a_cut_refuses_a_tool_that_is_not_a_cylinder_in_the_kernels_words() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":4.0,"height":4.0,"below":5.0,"above":5.0}}"#,
    );

    let refused = answer(
        &mut driver,
        r#"{"id":"doc.cut","params":{"target":"f1","tool":"f2"}}"#,
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert_eq!(
        message,
        "unsupported capability `boolean removal`: the tool must be a cylinder: one \
         cylindrical wall and two planar ends"
    );
}

#[test]
fn a_body_written_as_step_can_be_read_back_into_the_document() {
    // The other half of A1: the same reader a person's file goes through, reached from a
    // command, and the body it produces is the one that was written.

    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let target = std::env::temp_dir().join(format!("cadio-import-{}.step", std::process::id()));
    let written = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.export_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");

    let imported = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(imported["ok"], json!(true), "{imported}");
    assert_eq!(imported["result"]["faces"], json!(6), "{imported}");
    let volume = imported["result"]["volume"].as_f64().expect("a volume");
    assert!((volume - 2000.0).abs() < 1e-9, "the same box: {volume}");

    // The body is re-read from its file, so a file that has gone says so by path.
    let _ = std::fs::remove_file(&target);
    let missing = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(missing["ok"], json!(false), "{missing}");
    let message = missing["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("cadio-import-"), "{message}");
}

#[test]
fn an_imported_file_with_a_surface_outside_the_subset_is_refused_by_name() {
    // A hyperbola is outside the subset. (A B-spline surface, a torus, and a parabola were
    // earlier examples here until later waves taught the reader to read them.)

    let mut driver = Driver::new();
    let target = std::env::temp_dir().join(format!("cadio-hyperbola-{}.step", std::process::id()));
    let text = "ISO-10303-21;\nHEADER;\n\
        FILE_DESCRIPTION(('a file with one entity this subset cannot read'),'2;1');\n\
        FILE_NAME('x','',(''),(''),'','','');\n\
        FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
        #1=HYPERBOLA('',#2,1.0,2.0);\n\
        ENDSEC;\nEND-ISO-10303-21;\n";
    std::fs::write(&target, text).expect("the file is written");

    let refused = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("HYPERBOLA"),
        "the entity is named: {message}"
    );
    let _ = std::fs::remove_file(&target);
}

#[test]
fn importing_a_file_from_another_unit_is_refused_rather_than_converted() {
    // 20 mm and 20 cm are the same digits and different parts. The reader has no conversion,
    // so it says which unit the file is in rather than guessing.

    let mut centimetres = Driver::new();
    answer(
        &mut centimetres,
        r#"{"id":"doc.new","params":{"unit":"cm","discard":true}}"#,
    );
    answer(
        &mut centimetres,
        r#"{"id":"doc.create_body","params":{"width":2.0,"height":1.0,"below":0.5,"above":0.5}}"#,
    );
    let target = std::env::temp_dir().join(format!("cadio-cm-{}.step", std::process::id()));
    let written = answer(
        &mut centimetres,
        &format!(
            r#"{{"id":"doc.export_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(written["ok"], json!(true), "{written}");

    let mut millimetres = Driver::new();
    let refused = answer(
        &mut millimetres,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(target.to_string_lossy())
        ),
    );
    assert_eq!(refused["ok"], json!(false), "{refused}");
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("cm"), "{message}");
    assert!(message.contains("mm"), "{message}");
    let _ = std::fs::remove_file(&target);
}

#[test]
fn an_assembly_of_assemblies_is_one_line_of_parts() {
    // Two sub-assemblies of three parts each are six parts, on the line for the part: the
    // bill resolves the chain rather than reporting the sub-assemblies as if they were parts.

    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    let inner = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","x":40.0,"quantity":3}}"#,
    );
    assert_eq!(inner["ok"], json!(true), "{inner}");
    let outer = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f2","x":80.0,"quantity":2}}"#,
    );
    assert_eq!(outer["ok"], json!(true), "{outer}");
    // An assembly occurrence is a grouping, not geometry of its own.
    assert_eq!(outer["result"]["faces"], json!(null), "{outer}");

    let bill = answer(&mut driver, r#"{"id":"observe.bom","params":{}}"#);
    assert_eq!(bill["ok"], json!(true), "{bill}");
    let rows = bill["result"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "one part, six of it: {bill}");
    assert_eq!(rows[0]["definition"], json!("f1"), "{bill}");
    assert_eq!(rows[0]["quantity"], json!(6), "{bill}");
    let volume = rows[0]["volume"].as_f64().expect("a total");
    assert!((volume - 12000.0).abs() < 1e-9, "six of 2000: {volume}");

    // Rebinding the inner assembly to five parts each makes ten.
    let rebound = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f2","params":{"quantity":5}}}"#,
    );
    assert_eq!(rebound["ok"], json!(true), "{rebound}");
    let bill = answer(&mut driver, r#"{"id":"observe.bom","params":{}}"#);
    assert_eq!(bill["result"][0]["quantity"], json!(10), "{bill}");
}

#[test]
fn an_occurrence_chain_that_returns_to_itself_is_refused() {
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","quantity":1}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f2","quantity":1}}"#,
    );

    // f3 shows f2, so making f2 show f3 closes the loop.
    let cyclic = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f2","params":{"definition":"f3"}}}"#,
    );
    assert_eq!(cyclic["ok"], json!(false), "{cyclic}");
    let message = cyclic["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("cycle") || message.contains("itself"),
        "{message}"
    );

    // And an occurrence still refuses to be edited as if it were a part.
    let shaped = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f2","params":{"width":5.0}}}"#,
    );
    assert_eq!(shaped["ok"], json!(false), "{shaped}");
    assert!(
        shaped["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("occurrence"),
        "{shaped}"
    );
}

#[test]
fn two_bodies_of_planar_faces_are_combined_from_a_command() {
    // Reachable, not only callable from a kernel test: the union and the intersection of two
    // boxes meet at a 5 × 5 × 6 corner and the volumes are exact.
    let build = |driver: &mut Driver| {
        answer(
            driver,
            r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[10.0,0.0],[10.0,10.0],[0.0,10.0]],"below":5.0,"above":5.0}}"#,
        );
        answer(
            driver,
            r#"{"id":"doc.create_profile","params":{"points":[[5.0,5.0],[15.0,5.0],[15.0,15.0],[5.0,15.0]],"below":1.0,"above":9.0}}"#,
        );
        answer(driver, r#"{"id":"doc.place","params":{"id":"f2","x":0}}"#);
    };

    let mut union = Driver::new();
    build(&mut union);
    let combined = answer(
        &mut union,
        r#"{"id":"doc.combine","params":{"a":"f1","b":"f2","operation":"union"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");
    let volume = combined["result"]["volume"].as_f64().expect("a volume");
    assert!(
        (volume - 1850.0).abs() <= 1e-9,
        "two 1000 boxes less a 150 corner: {volume}"
    );

    let mut intersection = Driver::new();
    build(&mut intersection);
    let overlap = answer(
        &mut intersection,
        r#"{"id":"doc.combine","params":{"a":"f1","b":"f2","operation":"intersection"}}"#,
    );
    assert_eq!(overlap["ok"], json!(true), "{overlap}");
    let volume = overlap["result"]["volume"].as_f64().expect("a volume");
    assert!((volume - 150.0).abs() <= 1e-9, "the corner: {volume}");

    // The sources are suppressed rather than deleted, and one undo brings them back.
    let undone = answer(&mut intersection, r#"{"id":"doc.undo","params":{}}"#);
    assert_eq!(undone["ok"], json!(true), "{undone}");
    let alive: Vec<bool> = intersection
        .session()
        .features()
        .iter()
        .take(2)
        .map(|feature| feature.suppressed)
        .collect();
    assert_eq!(alive, vec![false, false], "one undo restores both");
}

#[test]
fn combining_two_bodies_names_the_missing_one() {
    // With one body named and the other missing, the refusal says which half is missing rather
    // than picking a body the caller did not mean.
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[0.0,0.0],[10.0,0.0],[10.0,10.0],[0.0,10.0]],"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{"points":[[5.0,5.0],[15.0,5.0],[15.0,15.0],[5.0,15.0]],"below":1.0,"above":9.0}}"#,
    );

    answer(
        &mut driver,
        r#"{"id":"doc.place","params":{"id":"f2","x":0}}"#,
    );

    let only_one = answer(
        &mut driver,
        r#"{"id":"doc.combine","params":{"a":"f1","operation":"union"}}"#,
    );
    assert_eq!(only_one["ok"], json!(false), "{only_one}");
    assert!(
        only_one["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("second"),
        "{only_one}"
    );

    let combined = answer(
        &mut driver,
        r#"{"id":"doc.combine","params":{"a":"f1","b":"f2","operation":"union"}}"#,
    );
    assert_eq!(combined["ok"], json!(true), "{combined}");
    let volume = combined["result"]["volume"].as_f64().expect("a volume");
    assert!((volume - 1850.0).abs() <= 1e-9, "the two boxes: {volume}");
}

#[test]
fn the_documented_refusals_are_the_ones_the_surfaces_print() {
    // The architecture note says a test breaks if the quoted refusals drift. This is that test:
    // every sentence in the note's block is produced here by the code that owns it.

    let note = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/architecture.md"
    ))
    .expect("the architecture note is in the tree");

    // The cut's sentence, from the command surface.
    let mut driver = Driver::new();
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut driver,
        r#"{"id":"doc.create_body","params":{"width":4.0,"height":4.0,"below":5.0,"above":5.0}}"#,
    );
    let cut = answer(
        &mut driver,
        r#"{"id":"doc.cut","params":{"target":"f1","tool":"f2"}}"#,
    );
    let cut_message = cut["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&cut_message),
        "the note quotes the cut: {cut_message}"
    );

    // The occurrence's sentence, which is the model's own error.
    let occurrence = answer(
        &mut driver,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","quantity":0}}"#,
    );
    let occurrence_message = occurrence["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&occurrence_message),
        "the note quotes the occurrence: {occurrence_message}"
    );

    // The intersection's sentence, from the kernel.
    let oblique = cadio_model::SurfaceDef::cylinder(
        cadio_model::Point3::new(0.0, 0.0, 0.0),
        cadio_model::Vector3::new(1.0, 0.0, 1.0),
        1.0,
    );
    let upright = cadio_model::SurfaceDef::cylinder(
        cadio_model::Point3::new(0.0, 0.0, 0.0),
        cadio_model::Vector3::new(0.0, 0.0, 1.0),
        2.0,
    );
    let refusal = cadio_kernel::intersect::surface_intersection(&upright, &oblique, 1e-9)
        .expect_err("oblique axes are outside the closure");
    assert!(
        note.contains(refusal.words()),
        "the note quotes the intersection: {}",
        refusal.words()
    );

    // The cycle's sentence, from a rebinding that would close the loop.
    let mut cycle = Driver::new();
    answer(
        &mut cycle,
        r#"{"id":"doc.create_body","params":{"width":20.0,"height":10.0,"below":5.0,"above":5.0}}"#,
    );
    answer(
        &mut cycle,
        r#"{"id":"doc.occurrence","params":{"definition":"f1","quantity":1}}"#,
    );
    answer(
        &mut cycle,
        r#"{"id":"doc.occurrence","params":{"definition":"f2","quantity":1}}"#,
    );
    let cyclic = answer(
        &mut cycle,
        r#"{"id":"doc.set_params","params":{"id":"f2","params":{"definition":"f3"}}}"#,
    );
    let cycle_message = cyclic["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&cycle_message),
        "the note quotes the cycle: {cycle_message}"
    );

    // The arc's three sentences: no circle through three points on a line, an arc that
    // names a point the outline does not have, and an uneven stretch of an outline whose
    // segment is an arc.
    let collinear = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "arcs":[{"after":0,"through":[10,0]}],
            "below":5.0,"above":5.0}}"#,
    );
    let collinear_message = collinear["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&collinear_message),
        "the note quotes the collinear arc: {collinear_message}"
    );

    let missing = answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "arcs":[{"after":7,"through":[10,20]}],
            "below":5.0,"above":5.0}}"#,
    );
    let missing_message = missing["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&missing_message),
        "the note quotes the missing arc point: {missing_message}"
    );

    answer(
        &mut driver,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[1.6,0],[1.6,0.5],[0,0.5]],
            "arcs":[{"after":2,"through":[0.8,1.3]}],
            "below":5.0,"above":5.0}}"#,
    );
    let stretched = answer(
        &mut driver,
        r#"{"id":"doc.set_params","params":{"id":"f3","params":{"height":2.0}}}"#,
    );
    let stretched_message = stretched["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&stretched_message),
        "the note quotes the uneven stretch: {stretched_message}"
    );

    // The dimension's three sentences, from a drawn outline.
    let mut sized = Driver::new();
    answer(
        &mut sized,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "below":5.0,"above":5.0}}"#,
    );
    let wrong_kind = answer(
        &mut sized,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"radius","value":3.0}}"#,
    );
    let wrong_kind_message = wrong_kind["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&wrong_kind_message),
        "the note quotes the wrong kind: {wrong_kind_message}"
    );

    answer(
        &mut sized,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"length","value":30.0}}"#,
    );
    let twice = answer(
        &mut sized,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":0,"kind":"length","value":40.0}}"#,
    );
    let twice_message = twice["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    let twice_prefix = twice_message.split(" [").next().unwrap_or(&twice_message);
    assert!(
        note.contains(twice_prefix),
        "the note quotes the conflicting dimension refusal: {twice_message}"
    );

    // A driver of its own, so the arc's outline is `f1` and the quoted sentence is the one
    // the note carries.
    let mut bowed = Driver::new();
    answer(
        &mut bowed,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[1.6,0],[1.6,0.5],[0,0.5]],
            "arcs":[{"after":2,"through":[0.8,1.3]}],
            "below":5.0,"above":5.0}}"#,
    );
    let length_on_arc = answer(
        &mut bowed,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"length","value":2.0}}"#,
    );
    let length_on_arc_message = length_on_arc["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&length_on_arc_message),
        "the note quotes the length on an arc: {length_on_arc_message}"
    );

    // The radius sentence: an arc that is not a half turn cannot be pulled by its radius.
    let mut shallow = Driver::new();
    answer(
        &mut shallow,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[4,0],[4,2],[0,2]],
            "arcs":[{"after":2,"through":[3.2,2.8]}],
            "below":5.0,"above":5.0}}"#,
    );
    let not_half = answer(
        &mut shallow,
        r#"{"id":"doc.dimension","params":{"id":"f1","segment":2,"kind":"radius","value":5.0}}"#,
    );
    let not_half_message = not_half["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&not_half_message),
        "the note quotes the radius on a shallow arc: {not_half_message}"
    );

    // The blend's sentences, from a drawn prism.
    let mut prism = Driver::new();
    answer(
        &mut prism,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "below":5.0,"above":5.0}}"#,
    );
    // A prism taller than it is wide, so the radius passes the height rule and fails the one
    // about the edge beside it.
    answer(
        &mut prism,
        r#"{"id":"doc.create_profile","params":{
            "points":[[0,0],[20,0],[20,10],[0,10]],
            "below":20.0,"above":20.0}}"#,
    );
    let long = answer(
        &mut prism,
        r#"{"id":"doc.fillet_top","params":{"id":"f2","segment":0,"radius":15.0}}"#,
    );
    let long_message = long["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    assert!(
        note.contains(&long_message),
        "the note quotes the radius that is too long: {long_message}"
    );

    // The cross-unit sentence, from a real file written in centimetres.
    let centimetres = std::env::temp_dir().join(format!("cadio-cm-{}.step", std::process::id()));
    let body = cadio_kernel::extrude(
        &cadio_model::Profile::rectangle(2.0, 1.0),
        cadio_kernel::capability::Limit::offset(0.5),
        cadio_kernel::capability::Limit::offset(0.5),
        cadio_model::Tolerance::default(),
    )
    .expect("a body in centimetres");
    cadio_exchange::write_step(&centimetres, &body, cadio_model::Unit::Centimetre)
        .expect("written in centimetres");
    let crossed = answer(
        &mut driver,
        &format!(
            r#"{{"id":"doc.import_step","params":{{"path":{}}}}}"#,
            json!(centimetres.to_string_lossy())
        ),
    );
    let crossed_message = crossed["error"]["message"]
        .as_str()
        .expect("a refusal in words")
        .to_owned();
    let tail = "importing across units needs a conversion this reader does not have";
    assert!(crossed_message.contains(tail), "{crossed_message}");
    assert!(note.contains(tail), "the note quotes the unit sentence");
    let _ = std::fs::remove_file(&centimetres);

    // The STEP reader's sentence, from a file that states a hyperbola.
    let path = std::env::temp_dir().join(format!("cadio-hyperbola-{}.step", std::process::id()));
    std::fs::write(
        &path,
        "ISO-10303-21;\nHEADER;\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n\
         #1=HYPERBOLA('',#2,1.0,2.0);\nENDSEC;\nEND-ISO-10303-21;\n",
    )
    .expect("a file");
    let step = cadio_exchange::read_step(&path).expect_err("a hyperbola is outside the subset");
    assert!(
        note.contains(&step.to_string()),
        "the note quotes the STEP reader: {step}"
    );
    let _ = std::fs::remove_file(&path);
}
