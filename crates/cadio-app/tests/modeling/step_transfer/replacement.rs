use super::{check_transfer, run_plan};
use serde_json::json;

#[test]
fn replacing_a_cap_keeps_its_absolute_height_and_later_offsets_on_resize() {
    let tmp = crate::support::TempDirGuard::new("cap-replacement");
    let plate = tmp.path("plate.step");
    let cut = tmp.path("cut.step");
    let saved = tmp.path("plate.cadio");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":60,"height":36,"below":4,"above":4}},
            {"id":"doc.fillet","params":{"id":"f1","radius":3}},
            {"id":"doc.replace_face","params":{"id":"f1","face":9,"surface":{"kind":"plane","origin":[0,0,7],"normal":[0,0,1]},"sense":"forward"}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"above":5,"width":70}}},
            {"id":"doc.export_step","params":{"id":"f1","path":plate}},
            {"id":"doc.create_cylinder","params":{"radius":4,"height":28}},
            {"id":"doc.place","params":{"id":"f2","x":0}},
            {"id":"doc.cut","params":{"target":"f1","tool":"f2"}},
            {"id":"doc.replace_face","params":{"id":"f3","face":9,"surface":{"kind":"plane","origin":[0,0,8],"normal":[0,0,1]},"sense":"forward"}},
            {"id":"doc.offset_faces","params":{"id":"f3","faces":[9],"distance":1}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"height":40}}},
            {"id":"doc.export_step","params":{"id":"f3","path":cut}}
        ]),
    );
    let pi = std::f64::consts::PI;
    let section = |height: f64| 70. * height - (4. - pi) * 9.;
    for (path, faces, volume, z) in [
        (plate, "10", section(36.) * 11., "1.5"),
        (cut, "11", (section(40.) - 16. * pi) * 13., "2.5"),
    ] {
        check_transfer(&path, &[faces, &volume.to_string(), "0", "0", z]);
        let body = cadio_exchange::read_step(&path).unwrap().0;
        assert!((cadio_kernel::mass::volume(&body) - volume).abs() < 1e-8);
    }
}

#[test]
fn the_base_cannot_move_past_an_anchored_cap() {
    use cadio_app::session::driver::Driver;
    let mut driver = Driver::new();
    driver
        .call(
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        )
        .unwrap();
    driver
        .call("doc.fillet", json!({"id":"f1","radius":3}))
        .unwrap();
    driver
        .call(
            "doc.replace_face",
            json!({
                "id":"f1","face":9,
                "surface":{"kind":"plane","origin":[0,0,-2],"normal":[0,0,1]},
                "sense":"forward"
            }),
        )
        .unwrap();
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let undo = driver.session().undo_depth();
    driver
        .call("doc.set_params", json!({"id":"f1","params":{"below":1}}))
        .expect_err("the base would pass the fixed cap");
    assert_eq!(driver.session().undo_depth(), undo);
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );
    driver
        .call("doc.set_params", json!({"id":"f1","params":{"below":5}}))
        .unwrap();
    let volume = driver
        .session()
        .document_feature("f1")
        .unwrap()
        .volume()
        .unwrap();
    let area = 60. * 36. - (4. - std::f64::consts::PI) * 9.;
    assert!((volume - 3. * area).abs() < 1e-8);
}

#[test]
fn fixed_limits_use_the_sketch_origin_after_the_sweep_recenters() {
    let tmp = crate::support::TempDirGuard::new("recentered-plate");
    let saved = tmp.path("plate.cadio");
    let plate = tmp.path("plate.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":60,"height":36,"below":4,"above":4}},
            {"id":"doc.fillet","params":{"id":"f1","radius":3}},
            {"id":"doc.replace_face","params":{"id":"f1","face":9,"surface":{"kind":"plane","origin":[0,0,-2],"normal":[0,0,1]},"sense":"forward"}},
            {"id":"doc.replace_face","params":{"id":"f1","face":9,"surface":{"kind":"plane","origin":[0,0,-1],"normal":[0,0,1]},"sense":"forward"}},
            {"id":"doc.offset_faces","params":{"id":"f1","faces":[2],"distance":2}},
            {"id":"doc.replace_face","params":{"id":"f1","face":2,"surface":{"kind":"plane","origin":[33,0,0],"normal":[1,0,0]},"sense":"forward"}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"below":5,"width":70}}},
            {"id":"doc.export_step","params":{"id":"f1","path":plate}}
        ]),
    );
    // X spans [-35, 33] and Z spans [-5, -1], irrespective of intermediate sweep origins.
    let volume = (68. * 36. - (4. - std::f64::consts::PI) * 9.) * 4.;
    let body = cadio_exchange::read_step(&plate).unwrap().0;
    let actual = cadio_kernel::mass::volume(&body);
    assert!(
        (actual - volume).abs() < 1e-8,
        "expected {volume}, got {actual}"
    );
    check_transfer(&plate, &["10", &volume.to_string(), "-1", "0", "-3"]);
}
