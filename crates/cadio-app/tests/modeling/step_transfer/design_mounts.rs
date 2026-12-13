use super::{check_transfer, run_plan};
use crate::support::TempDirGuard;
use serde_json::json;

const SOURCE: &str = r#"use cadio_design::{Assembly,Part,Placement,mm};
pub fn plate()->Part {
    let width=60.0;
    Part::new("plate").box_("stock",width,36.0,4.0,4.0)
}
pub fn carrier()->Result<Assembly,String> {
    let mut assembly=Assembly::new("carrier");
    assembly=assembly.place("plate",Placement::at(mm(12.0),mm(0.0),mm(0.0)),2)?;
    Ok(assembly)
}
pub fn module()->Result<Assembly,String> {
    let mut assembly=Assembly::new("module");
    assembly=assembly.place("carrier",Placement::at(mm(80.0),mm(0.0),mm(0.0)).turned(90.0),3)?;
    Ok(assembly)
}"#;

#[test]
fn a_saved_sku_retains_its_carrier_mounts_and_placed_plates() {
    let dir = TempDirGuard::new("sku-mounts");
    let doc = dir.path("design.cadio");
    let out = dir.path("assembly.step");
    run_plan(
        &dir.path(""),
        json!([
            {"id":"doc.apply_rust_dsl","params":{"source":SOURCE}},
            {"id":"doc.set_configuration","params":{"name":"wide","parameters":{"width":70}}},
            {"id":"doc.activate_configuration","params":{"name":"wide"}},
            {"id":"doc.save","params":{"path":doc}}
        ]),
    );
    let lift = run_plan(
        &dir.path(""),
        json!([
            {"id":"doc.open","params":{"path":doc}},
            {"id":"observe.rust_dsl","params":{}}
        ]),
    );
    let rust = &lift["steps"][1]["result"];
    assert_eq!(rust["complete"], true, "{rust}");
    let result = run_plan(
        &dir.path(""),
        json!([
            {"id":"doc.open","params":{"path":doc}},
            {"id":"doc.apply_rust_dsl","params":{"source":rust["source"]}},
            {"id":"observe.report","params":{}},
            {"id":"doc.export_step","params":{"path":out}}
        ]),
    );
    assert_eq!(result["steps"][2]["result"]["bodies"], 6);
    assert_eq!(result["steps"][3]["result"]["instances"], 6);
    let model = cadio_exchange::read_assembly(&out).unwrap();
    let mut mounts = std::collections::BTreeSet::new();
    for leaf in &model.instances {
        let names: Vec<_> = leaf
            .parents
            .iter()
            .map(|frame| frame.name.as_str())
            .collect();
        assert_eq!(names, ["module", "carrier"]);
        mounts.insert(&leaf.parents[1].usage);
        assert!((leaf.placement.spin - 90.).abs() < 1e-8);
    }
    assert_eq!(mounts.len(), 3);
    let mut args = vec!["36", "120960"];
    args.extend(["80", "12", "0"].repeat(6));
    check_transfer(&out, &args);
}

#[test]
fn a_bad_mount_is_refused_before_adding_an_instance() {
    let mut driver = cadio_app::session::driver::Driver::new();
    driver
        .call(
            "doc.create_body",
            json!({"width":10,"height":10,"above":1,"below":1}),
        )
        .unwrap();
    let base = driver.session().program().to_vec();
    let frame = json!({"product":"carrier","usage":"slot","name":"plate carrier","quantity":1,"placement":cadio_model::OccurrencePlacement::at_origin()});
    let mut empty = frame.clone();
    empty["quantity"] = json!(0);
    for path in [json!([empty]), json!([frame, frame])] {
        let err = driver
            .call(
                "doc.occurrence",
                json!({"definition":"f1","assembly_path":path}),
            )
            .unwrap_err();
        assert!(err.to_string().contains("assembly"), "{err}");
        assert_eq!(driver.session().program(), base);
    }
}
