//! Copy a constrained unit twice alongside an unrelated occurrence of its base.
use super::super::support::TempDirGuard;
use super::{check_transfer, run_plan};
use serde_json::json;

fn product(mate: &str) -> String {
    r#"use cadio_design::{Assembly,Part,Placement,mm,MateKind,TopologyAnchor};
pub fn base()->Part { Part::new("base").box_("block",10.0,10.0,1.0,1.0) }
pub fn cap()->Part { Part::new("cap").box_("stock",10.0,10.0,1.0,1.0) }
pub fn product()->Result<Assembly,String> {
    let mut unit=Assembly::new("unit");
    unit=unit.place("base",Placement::origin(),1)?;
    unit=unit.place("cap",Placement::at(mm(12.0),mm(0.0),mm(0.0)),1)?;
    unit=unit.fit("base","cap",mm(0.0),mm(0.001))?;
    MATE
    let mut assembly=Assembly::new("product");
    assembly=assembly.place("base",Placement::at(mm(150.0),mm(0.0),mm(0.0)),1)?;
    assembly=assembly.place_assembly(&unit,Placement::at(mm(40.0),mm(0.0),mm(0.0)).turned(90.0))?;
    assembly=assembly.place_assembly(&unit,Placement::at(mm(-40.0),mm(0.0),mm(20.0)).tilted(90.0))?;
    Ok(assembly)
}"#
    .replace("MATE", mate)
}

#[test]
fn a_floating_cap_is_reported_once_per_mount_after_reopen() {
    let tmp = TempDirGuard::new("composed-fit");
    let doc = tmp.path("product.cadio");
    let out = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.apply_rust_dsl","params":{"source":product("")}},
            {"id":"observe.lint","params":{}},
            {"id":"doc.save","params":{"path":doc}},
            {"id":"doc.open","params":{"path":doc}},
            {"id":"observe.lint","params":{}}
        ]),
    );
    for index in [1, 4] {
        let report = &out["steps"][index]["result"];
        assert_eq!(report["clean"], false);
        let errors = report["findings"].as_array().unwrap();
        assert_eq!(errors.len(), 2);
        for (base, cap) in [(2, 1), (3, 2)] {
            let pair = json!([format!("product/base#{base}"), format!("product/cap#{cap}")]);
            assert!(errors.iter().any(|e| e["code"] == "fit_mismatch"
                && e["bodies"] == pair
                && (e["value"].as_f64().unwrap() - 2.).abs() < 1e-8));
        }
    }
}

#[test]
fn repeated_mates_follow_only_their_own_base_through_edit_and_undo() {
    let source = product(
        r#"unit=unit.mate(
        "seat",
        TopologyAnchor::new("unit/base#1",[0.0,0.0,0.0],[0.0,0.0,1.0],[1.0,0.0,0.0],"base"),
        TopologyAnchor::new("unit/cap#1",[0.0,0.0,0.0],[0.0,0.0,1.0],[1.0,0.0,0.0],"cap"),
        MateKind::Fastened {offset:[10.0,0.0,0.0],angles:[0.0,0.0,0.0]},
    )?;"#,
    );
    check_edit(&source, "product/base#2");
    let named = source
        .replace("fn product()", "fn unit()")
        .replace(
            "    let mut assembly=",
            "    Ok(unit)\n}\npub fn product()->Result<Assembly,String>{\n    let mut assembly=",
        )
        .replace("&unit,", "\"unit\",");
    check_edit(&named, "product/unit/base#1");
}

fn check_edit(source: &str, target: &str) {
    let tmp = TempDirGuard::new("composed-mate");
    let doc = tmp.path("product.cadio");
    let moved = tmp.path("moved.step");
    let restored = tmp.path("restored.step");
    let out = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.apply_rust_dsl","params":{"source":source}},
            {"id":"doc.save","params":{"path":doc}},
            {"id":"doc.open","params":{"path":doc}},
            {"id":"observe.lint","params":{}},
            {"id":"doc.place","params":{"id":target,"x":45.0,"spin":90.0}},
            {"id":"observe.lint","params":{}},
            {"id":"doc.export_step","params":{"path":moved}},
            {"id":"doc.undo","params":{}},
            {"id":"observe.lint","params":{}},
            {"id":"doc.export_step","params":{"path":restored}}
        ]),
    );
    for i in [3, 5, 8] {
        assert_eq!(out["steps"][i]["result"]["clean"], true);
    }
    let lifted = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":doc}},
            {"id":"observe.rust_dsl","params":{}}
        ]),
    );
    let design = &lifted["steps"][1]["result"];
    assert_eq!(design["complete"], true);
    let again = tmp.path("lifted.step");
    let replay = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.apply_rust_dsl","params":{"source":design["source"]}},
            {"id":"observe.lint","params":{}},
            {"id":"doc.export_step","params":{"path":again}}
        ]),
    );
    assert_eq!(replay["steps"][1]["result"]["clean"], true);
    for (step, x) in [(moved, "45"), (restored, "40"), (again, "40")] {
        check_transfer(
            &step,
            &[
                "30", "1000", "150", "0", "0", x, "0", "0", x, "10", "0", "-40", "0", "20", "-30",
                "0", "20",
            ],
        );
    }
}
