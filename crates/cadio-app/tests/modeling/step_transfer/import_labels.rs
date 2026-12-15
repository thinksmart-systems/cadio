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
