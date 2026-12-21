use super::super::support::TempDirGuard;
use super::{check_transfer, run_plan};
use serde_json::json;
use std::f64::consts::PI;
use std::fs;

#[test]
fn a_narrow_equatorial_cut_survives_replay_and_transfer() {
    let tmp = TempDirGuard::new("shared-equator");
    let stock = tmp.path("sphere.step");
    let project = tmp.path("lens.cadio");
    let live = tmp.path("live.step");
    let reopened = tmp.path("reopened.step");
    fs::write(
        &stock,
        include_bytes!("../../../../../fixtures/exchange/shared-equator.step"),
    )
    .unwrap();
    let result = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_step","params":{"path":stock}},
            {"id":"doc.place","params":{"id":"f1","x":0.}},
            {"id":"doc.import_step","params":{"path":stock}},
            {"id":"doc.place","params":{"id":"f2","z":0.01}},
            {"id":"doc.combine","params":{"a":"f1","b":"f2","operation":"intersection"}},
            {"id":"observe.document","params":{}},
            {"id":"doc.export_step","params":{"id":"f3","path":live}},
            {"id":"doc.save","params":{"path":project}},
            {"id":"doc.open","params":{"path":project}},
            {"id":"observe.document","params":{}},
            {"id":"doc.export_step","params":{"id":"f3","path":reopened}}
        ]),
    );
    // Two equal caps meet halfway between the centres.
    let h = 10. - 0.005;
    let volume = 2. * PI * h * h * (10. - h / 3.);
    for index in [5, 9] {
        let lens = &result["steps"][index]["result"]["features"][2];
        assert!((lens["volume"].as_f64().unwrap() - volume).abs() < 1e-7);
    }
    assert_eq!(fs::read(live).unwrap(), fs::read(&reopened).unwrap());
    check_transfer(&reopened, &["2", &volume.to_string(), "0", "0", "0.005"]);
}

#[test]
fn a_shared_equator_exposes_two_distinct_face_extents() {
    let tmp = TempDirGuard::new("equator-bounds");
    let stock = tmp.path("sphere.step");
    fs::write(
        &stock,
        include_bytes!("../../../../../fixtures/exchange/shared-equator.step"),
    )
    .unwrap();
    let result = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_step","params":{"path":stock}},
            {"id":"observe.topology","params":{"body_id":"f1","kind":"faces"}}
        ]),
    );
    let faces = result["steps"][1]["result"]["faces"].as_array().unwrap();
    assert_eq!(faces.len(), 2);
    for (lo, hi) in [(-10., 0.), (0., 10.)] {
        assert!(
            faces
                .iter()
                .any(|f| f["bbox"] == json!([[-10., -10., lo], [10., 10., hi]])),
            "{faces:?}"
        );
    }
}
