use super::{check_transfer, cube_step, fs, json, run_plan};

#[test]
fn the_same_part_in_two_directories_yields_the_same_bill_and_step() {
    let deliver = |folder: &str| {
        let tmp = super::super::support::TempDirGuard::new(folder);
        let source = tmp.path("motor plate.step");
        let project = tmp.path("stand.cadio");
        let output = tmp.path("stand.step");
        fs::write(&source, cube_step(8.)).unwrap();
        run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.import_step","params":{"path":source}},
                {"id":"doc.occurrence","params":{"definition":"f1","x":25}},
                {"id":"doc.save","params":{"path":project}}
            ]),
        );
        // Reopening must still find the recorded source in this directory.
        fs::write(&source, cube_step(10.)).unwrap();
        let run = run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.open","params":{"path":project}},
                {"id":"observe.bom","params":{}},
                {"id":"doc.export_step","params":{"path":output}}
            ]),
        );
        let bill = &run["steps"][1]["result"];
        assert_eq!(bill[0]["name"], "Imported motor plate.step");
        let volume = bill[0]["volume"].as_f64().expect("measured volume");
        assert!((volume - 1000.).abs() <= 1000. * f64::EPSILON, "{volume}");
        let text = fs::read_to_string(&output).unwrap();
        assert!(text.contains("'Imported motor plate.step'"));
        assert!(!text.contains(folder));
        check_transfer(&output, &["6", "1000", "25", "0", "0"]);
        (bill.clone(), text)
    };
    assert_eq!(deliver("private-source-a"), deliver("private-source-b"));
}

#[test]
fn identical_product_ids_across_assembly_levels_survive_reopen_and_export() {
    let tmp = super::super::support::TempDirGuard::new("step-product-roles");
    let input = tmp.path("shared.step");
    let saved = tmp.path("shared.cadio");
    let output = tmp.path("result.step");
    // The outer container, the nested unit with its own solid and the two
    // occurrences of a single plate all use the same product identifiers.
    let outer = "\
#401=PRODUCT('plate','plate','',(#321));
#402=PRODUCT_DEFINITION_FORMATION('','',#401);
#403=PRODUCT_DEFINITION('design','',#402,#324);
#404=PRODUCT_DEFINITION_SHAPE('','',#403);
#405=SHAPE_DEFINITION_REPRESENTATION(#404,#406);
#406=SHAPE_REPRESENTATION('outer',(#312),#349);
#407=NEXT_ASSEMBLY_USAGE_OCCURRENCE('outer','unit','',#403,#327,$);
#408=PRODUCT_DEFINITION_SHAPE('','',#407);
#409=ITEM_DEFINED_TRANSFORMATION('','',#312,#312);
#410=(REPRESENTATION_RELATIONSHIP('outer','',#406,#334)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#409)SHAPE_REPRESENTATION_RELATIONSHIP());
#411=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#410,#408);
";
    let source = include_str!("../../../../../fixtures/exchange/assembly-two-plates.step")
        .replace("'assembly',(#310,#311)", "'assembly',(#153,#310,#311,#312)")
        .replace("'root','root'", "'plate','plate'")
        .replace(
            "PRODUCT_DEFINITION('assembly'",
            "PRODUCT_DEFINITION('design'",
        )
        .replace("ENDSEC;\nEND-ISO", &format!("{outer}ENDSEC;\nEND-ISO"));
    fs::write(&input, source).unwrap();
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_assembly","params":{"path":input}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    let run = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"observe.bom","params":{}},
            {"id":"doc.export_step","params":{"path":output}}
        ]),
    );
    let bill = run["steps"][1]["result"].as_array().unwrap();
    assert_eq!(bill.len(), 2);
    let parts = cadio_exchange::read_assembly(&output).unwrap().instances;
    assert_eq!(parts.len(), 3);
    check_transfer(
        &output,
        &["18", "6000", "0", "0", "0", "30", "0", "0", "0", "40", "0"],
    );
}
