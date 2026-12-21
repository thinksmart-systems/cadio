use super::super::support::TempDirGuard;
use super::{check_transfer, run_plan};
use serde_json::json;
use std::f64::consts::PI;

#[test]
fn a_complete_ring_survives_step_transfer_and_reexport() {
    let tmp = TempDirGuard::new("complete-ring");
    let original = tmp.path("ring.step");
    let again = tmp.path("again.step");
    let (major, minor) = (31.8, 1.5);
    let volume = 2. * PI * PI * major * minor * minor;
    let area = 4. * PI * PI * major * minor;
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.torus","params":{"major_radius":major,"minor_radius":minor}},
            {"id":"doc.export_step","params":{"path":original}}
        ]),
    );
    let result = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_step","params":{"path":original}},
            {"id":"observe.report","params":{}},
            {"id":"doc.export_step","params":{"path":again}}
        ]),
    );
    let report = &result["steps"][1]["result"];
    assert!((report["area"].as_f64().unwrap() - area).abs() < 1e-7);
    assert!((report["volume"].as_f64().unwrap() - volume).abs() < 1e-7);
    for path in [original, again] {
        check_transfer(&path, &["1", &volume.to_string(), "0", "0", "0"]);
    }
}

#[test]
fn a_reopened_assembly_transfers_both_turned_rings() {
    let tmp = TempDirGuard::new("placed-rings");
    let doc = tmp.path("rings.cadio");
    let step = tmp.path("rings.step");
    let source = r#"use cadio_design::{Part,Assembly,Placement,mm};
pub fn seal()->Part { Part::new("seal").torus("ring",12.5,2.75) }
pub fn product()->Result<Assembly,String> {
    let mut a=Assembly::new("product");
    a=a.place("seal",Placement::at(mm(12.0),mm(-25.0),mm(9.0)).tilted(34.0).turned(27.0),1)?;
    a=a.place("seal",Placement::at(mm(-50.0),mm(5.0),mm(7.0)).rolled(90.0),1)?;
    Ok(a)
}"#;
    let result = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.apply_rust_dsl","params":{"source":source}},
            {"id":"doc.save","params":{"path":doc}},
            {"id":"doc.open","params":{"path":doc}},
            {"id":"doc.export_step","params":{"path":step}}
        ]),
    );
    let export = &result["steps"][3]["result"];
    assert_eq!(export["definitions"], 1);
    assert_eq!(export["instances"], 2);
    let volume = 2. * 2. * PI * PI * 12.5 * 2.75 * 2.75;
    check_transfer(
        &step,
        &["2", &volume.to_string(), "12", "-25", "9", "-50", "5", "7"],
    );
}

#[test]
fn a_shaft_intersection_keeps_the_inside_band_across_the_seam() {
    use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};

    let tmp = TempDirGuard::new("inside-band");
    let step = tmp.path("common.step");
    let document = tmp.path("common.cadio");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.torus","params":{"major_radius":6,"minor_radius":2}},
            {"id":"doc.create_cylinder","params":{"radius":6,"height":8}},
            {"id":"doc.place","params":{"id":"f2","x":0}},
            {"id":"doc.combine","params":{"a":"f1","b":"f2","operation":"intersection"}},
            {"id":"doc.save","params":{"path":document}},
            {"id":"doc.open","params":{"path":document}},
            {"id":"doc.export_step","params":{"path":step}}
        ]),
    );
    // The inner half of a radius-2 disk revolved around the shaft axis.
    let expected = 24. * PI * PI - 32. * PI / 3.;
    if let Some(solids) = super::measure_solids(&step) {
        assert_eq!(solids.len(), 1);
        assert!((solids[0][12] - expected).abs() < 2e-5);
    }
    let (body, _) = cadio_exchange::read_step(&step).unwrap();
    cadio_kernel::validate::validate(&body).unwrap();
    let mesh = tessellate(&body, body.tolerance).unwrap();
    assert!(is_closed(&mesh));
    assert!((mesh_volume(&mesh) / expected - 1.).abs() < 0.001);
}
