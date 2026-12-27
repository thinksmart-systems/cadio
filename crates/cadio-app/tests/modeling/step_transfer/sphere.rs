use super::super::support::TempDirGuard;
use super::{check_transfer, run_plan};
use serde_json::json;
use std::f64::consts::PI;
use std::fs;

pub(super) const BALL_STEP: &str =
    include_str!("../../../../../fixtures/exchange/shared-equator.step");

#[test]
fn a_narrow_equatorial_cut_survives_replay_and_transfer() {
    let tmp = TempDirGuard::new("shared-equator");
    let stock = tmp.path("sphere.step");
    let project = tmp.path("lens.cadio");
    let live = tmp.path("live.step");
    let reopened = tmp.path("reopened.step");
    fs::write(&stock, BALL_STEP).unwrap();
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
    fs::write(&stock, BALL_STEP).unwrap();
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

#[test]
fn a_union_keeps_its_poles_before_and_after_transfer() {
    let tmp = TempDirGuard::new("union-extents");
    let stock = tmp.path("ball.step");
    let pair = tmp.path("pair.step");
    fs::write(&stock, BALL_STEP).unwrap();
    let result = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_step","params":{"path":stock}},
            {"id":"doc.place","params":{"id":"f1","x":0.0}},
            {"id":"doc.import_step","params":{"path":stock}},
            {"id":"doc.place","params":{"id":"f2","z":10.0}},
            {"id":"doc.combine","params":{"a":"f1","b":"f2","operation":"union"}},
            {"id":"observe.topology","params":{"body_id":"f3","kind":"faces"}},
            {"id":"doc.export_step","params":{"id":"f3","path":pair}},
            {"id":"doc.import_step","params":{"path":pair}},
            {"id":"observe.topology","params":{"body_id":"f4","kind":"faces"}}
        ]),
    );
    for step in [5, 8] {
        let faces = result["steps"][step]["result"]["faces"].as_array().unwrap();
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        for face in faces {
            let bounds = &face["bbox"];
            let a = bounds[0][2].as_f64().unwrap();
            let b = bounds[1][2].as_f64().unwrap();
            assert!(a < b, "{bounds}");
            low = low.min(a);
            high = high.max(b);
        }
        assert!(
            (low + 10.).abs() < 1e-8 && (high - 20.).abs() < 1e-8,
            "{faces:?}"
        );
    }
}

#[test]
fn a_transverse_union_keeps_the_two_major_caps_on_export() {
    let tmp = TempDirGuard::new("transverse-union");
    let stock = tmp.path("sphere.step");
    let output = tmp.path("union.step");
    fs::write(&stock, BALL_STEP).unwrap();
    let result = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_step","params":{"path":stock}},
            {"id":"doc.place","params":{"id":"f1","x":0.}},
            {"id":"doc.import_step","params":{"path":stock}},
            {"id":"doc.place","params":{"id":"f2","x":19.999}},
            {"id":"doc.combine","params":{"a":"f1","b":"f2","operation":"union"}},
            {"id":"doc.export_step","params":{"id":"f3","path":output}},
            {"id":"doc.import_step","params":{"path":output}}
        ]),
    );
    let h = 0.0005;
    let volume = 8000. * PI / 3. - 2. * PI * h * h * (10. - h / 3.);
    let report = &result["steps"][6]["result"];
    assert!((report["volume"].as_f64().unwrap() - volume).abs() < 1e-7);
    assert_eq!(report["closed"], true);
    check_transfer(&output, &["2", &volume.to_string(), "9.9995", "0", "0"]);
}

#[test]
fn the_upper_cap_can_be_selected_enlarged_and_reopened() {
    let tmp = TempDirGuard::new("enlarge-cap");
    let stock = tmp.path("sphere.step");
    let saved = tmp.path("pair.cadio");
    let output = tmp.path("pair.step");
    fs::write(&stock, BALL_STEP).unwrap();
    let result = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_step","params":{"path":stock}},
            {"id":"doc.place","params":{"id":"f1","x":0.}},
            {"id":"doc.import_step","params":{"path":stock}},
            {"id":"doc.place","params":{"id":"f2","z":10.}},
            {"id":"doc.combine","params":{"a":"f1","b":"f2","operation":"union"}},
            {"id":"observe.topology","params":{"body_id":"f3","kind":"faces"}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    let faces = result["steps"][5]["result"]["faces"].as_array().unwrap();
    assert_eq!(faces.len(), 2);
    let upper = faces
        .iter()
        .find(|f| f["bbox"][1][2] == 20.)
        .expect("upper pole");
    assert_eq!(upper["bbox"][0][2], 5.);
    let result = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.offset_faces","params":{"id":"f3","faces":[upper["face_id"]],"distance":2.}},
            {"id":"doc.save","params":{"path":saved}},
            {"id":"doc.open","params":{"path":saved}},
            {"id":"observe.document","params":{}},
            {"id":"doc.export_step","params":{"id":"f3","path":output}}
        ]),
    );
    // Two caps meet at z=2.8. Their first moments relative to their
    // individual centres cancel because the shared circle is identical.
    let cap = |r: f64, h: f64| PI * h * h * (r - h / 3.);
    let top = cap(12., 19.2);
    let volume = cap(10., 12.8) + top;
    let z = 10. * top / volume;
    for report in [
        &result["steps"][1]["result"],
        &result["steps"][4]["result"]["features"][2],
    ] {
        assert!((report["volume"].as_f64().unwrap() - volume).abs() < 1e-7);
        assert!((report["centroid"][2].as_f64().unwrap() - z).abs() < 1e-8);
    }
    check_transfer(
        &output,
        &["2", &volume.to_string(), "0", "0", &z.to_string()],
    );
}
