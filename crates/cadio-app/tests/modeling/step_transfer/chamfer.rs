use super::{check_transfer, run_plan};
use crate::support::TempDirGuard;
use cadio_app::session::driver::Driver;
use serde_json::json;

#[test]
fn the_bevel_remains_on_the_same_edge_after_stock_resize_and_replay() {
    let dir = TempDirGuard::new("plate-chamfer");
    let file = dir.path("stock.cadio");
    let step = dir.path("stock.step");
    let mut driver = Driver::new();
    for (command, args) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        ),
        ("doc.chamfer", json!({"id":"f1","edges":[0],"distance":1})),
        ("doc.set_params", json!({"id":"f1","params":{"width":70}})),
    ] {
        driver.call(command, args).unwrap();
    }
    let stock = driver.session().document_feature("f1").unwrap();
    assert_eq!(stock.face_count(), Some(7));
    assert!((stock.volume().unwrap() - 70. * (36. * 8. - 0.5)).abs() < 1e-8);
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let undo = driver.session().undo_depth();
    for (command, args) in [
        ("doc.cut_hole", json!({"id":"f1","radius":4})),
        ("doc.union_rod", json!({"id":"f1","radius":4,"reach":7})),
    ] {
        driver
            .call(command, args)
            .expect_err("the same edge number could refer to another side");
        assert_eq!(driver.session().undo_depth(), undo);
        assert_eq!(
            driver.call("observe.document", json!({})).unwrap().result,
            before
        );
    }
    driver
        .call("doc.set_params", json!({"id":"f1","params":{"height":0.5}}))
        .expect_err("the bevel no longer fits");
    assert_eq!(driver.session().undo_depth(), undo);
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );
    driver.call("doc.save", json!({"path":file})).unwrap();
    run_plan(
        &dir.path(""),
        json!([
            {"id":"doc.open","params":{"path":file}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"height":40}}},
            {"id":"doc.export_step","params":{"id":"f1","path":step}}
        ]),
    );
    let volume = 70. * (40. * 8. - 0.5);
    let y = 35. * (20. - 1. / 3.) / volume;
    let z = 35. * (4. - 1. / 3.) / volume;
    check_transfer(
        &step,
        &[
            "7",
            &volume.to_string(),
            "0",
            &y.to_string(),
            &z.to_string(),
        ],
    );
    let body = cadio_exchange::read_step(&step).unwrap().0;
    let centroid = cadio_kernel::mass::centroid(&body).unwrap();
    assert!(
        (centroid.y - y).abs() < 1e-8 && (centroid.z - z).abs() < 1e-8,
        "{centroid:?}"
    );
}

#[test]
fn the_chamfer_uses_the_displaced_stock_and_its_original_setbacks() {
    for (params, removed) in [
        (
            json!({"id":"f1","edges":[0],"distance_a":1,"distance_b":2}),
            1.,
        ),
        (json!({"id":"f1","edges":[0],"distance":1,"angle":45}), 0.5),
    ] {
        let mut driver = Driver::new();
        for (command, args) in [
            (
                "doc.create_body",
                json!({"width":60,"height":36,"below":4,"above":4}),
            ),
            (
                "doc.offset_faces",
                json!({"id":"f1","faces":[1],"distance":1}),
            ),
            ("doc.chamfer", params),
            ("doc.set_params", json!({"id":"f1","params":{"width":70}})),
        ] {
            driver.call(command, args).unwrap();
        }
        let stock = driver.session().document_feature("f1").unwrap();
        assert!((stock.volume().unwrap() - 71. * (36. * 8. - removed)).abs() < 1e-8);
    }
}

#[test]
fn the_bevel_on_a_rounded_plate_replays_after_the_round() {
    let dir = TempDirGuard::new("rounded-bevel");
    let file = dir.path("rounded.cadio");
    let step = dir.path("resized.step");
    run_plan(
        &dir.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":60,"height":36,"below":4,"above":4}},
            {"id":"doc.fillet","params":{"id":"f1","radius":3}},
            {"id":"doc.chamfer","params":{"id":"f1","edges":[0],"distance":1}},
            {"id":"doc.save","params":{"path":file}}
        ]),
    );
    run_plan(
        &dir.path(""),
        json!([
            {"id":"doc.open","params":{"path":file}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"width":70}}},
            {"id":"doc.export_step","params":{"id":"f1","path":step}}
        ]),
    );
    // The triangular setback occupies the straight 64 mm between the two R3 corners.
    let volume = (70. * 36. - (4. - std::f64::consts::PI) * 9.) * 8. - 32.;
    let y = 32. * (18. - 1. / 3.) / volume;
    let z = 32. * (4. - 1. / 3.) / volume;
    check_transfer(
        &step,
        &[
            "13",
            &volume.to_string(),
            "0",
            &y.to_string(),
            &z.to_string(),
        ],
    );
    let body = cadio_exchange::read_step(&step).unwrap().0;
    assert_eq!(body.face_count(), 13);
    cadio_kernel::validate::validate(&body).unwrap();
}

#[test]
fn the_bevel_face_is_edited_after_its_generating_chamfer() {
    for command in ["doc.offset_faces", "doc.move_faces"] {
        let mut driver = Driver::new();
        driver
            .call(
                "doc.create_body",
                json!({"width":60,"height":36,"below":4,"above":4}),
            )
            .unwrap();
        driver
            .call("doc.chamfer", json!({"id":"f1","edges":[0],"distance":1}))
            .unwrap();
        let stock = driver.session().document_feature("f1").unwrap();
        let body = stock.body.as_deref().unwrap();
        let (face, _) = cadio_kernel::direct::support_planes(body)
            .find(|(_, p)| p.normal.y < -0.5 && p.normal.z < -0.5)
            .unwrap();
        let args = if command == "doc.offset_faces" {
            json!({"id":"f1","faces":[face.value()],"distance":-0.5_f64.sqrt()})
        } else {
            json!({"id":"f1","faces":[face.value()],"translation":[0,0.5,0.5]})
        };
        // The edit doubles both setbacks. A replay before the bevel has no
        // diagonal support, and dropping the edit leaves a 1 mm setback.
        driver.call(command, args).unwrap();
        let volume = |d: &Driver| {
            d.session()
                .document_feature("f1")
                .unwrap()
                .volume()
                .unwrap()
        };
        assert!((volume(&driver) - 60. * (36. * 8. - 2.)).abs() < 1e-8);
        let temp = TempDirGuard::new("edited-bevel");
        let saved = temp.path("edited.cadio");
        driver.call("doc.save", json!({"path":saved})).unwrap();
        let mut driver = Driver::new();
        driver.call("doc.open", json!({"path":saved})).unwrap();
        driver
            .call("doc.set_params", json!({"id":"f1","params":{"width":70}}))
            .unwrap();
        assert!((volume(&driver) - 70. * (36. * 8. - 2.)).abs() < 1e-8);
    }
}
