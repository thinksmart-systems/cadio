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

#[test]
fn replacing_and_shifting_a_beveled_side_regenerates_the_bevel() {
    use cadio_app::session::driver::Driver;
    let tmp = crate::support::TempDirGuard::new("beveled-side");
    let saved = tmp.path("plate.cadio");
    let plate = tmp.path("plate.step");
    let mut d = Driver::new();
    d.call(
        "doc.create_body",
        json!({"width":60,"height":36,"below":4,"above":4}),
    )
    .unwrap();
    d.call("doc.chamfer", json!({"id":"f1","edges":[0],"distance":1}))
        .unwrap();
    let low = |d: &Driver| {
        let body = d
            .session()
            .document_feature("f1")
            .unwrap()
            .body
            .as_deref()
            .unwrap();
        cadio_kernel::direct::support_planes(body)
            .find(|(_, p)| p.normal.y < -0.99)
            .unwrap()
            .0
            .value()
    };
    let face = low(&d);
    d.call("doc.replace_face",json!({"id":"f1","face":face,"surface":{"kind":"plane","origin":[0,-21,0],"normal":[0,-1,0]},"sense":"forward"})).unwrap();
    let face = low(&d);
    d.call(
        "doc.offset_faces",
        json!({"id":"f1","faces":[face],"distance":1}),
    )
    .unwrap();
    let face = low(&d);
    d.call(
        "doc.move_faces",
        json!({"id":"f1","faces":[face],"translation":[0,-1,0]}),
    )
    .unwrap();
    d.call("doc.save", json!({"path":saved})).unwrap();
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"width":70,"height":40}}},
            {"id":"doc.export_step","params":{"id":"f1","path":plate}}
        ]),
    );
    // Y spans [-23, 20]. The triangular setback stays on the lower Y and Z edge.
    let volume = 70. * (43. * 8. - 0.5);
    let y = -1.5 + 35. * (21.5 - 1. / 3.) / volume;
    let z = 35. * (4. - 1. / 3.) / volume;
    let body = cadio_exchange::read_step(&plate).unwrap().0;
    assert!((cadio_kernel::mass::volume(&body) - volume).abs() < 1e-8);
    check_transfer(
        &plate,
        &[
            "7",
            &volume.to_string(),
            "0",
            &y.to_string(),
            &z.to_string(),
        ],
    );
}

#[test]
fn a_side_replacement_preserves_an_earlier_tilted_cap() {
    use cadio_app::session::driver::Driver;
    let tmp = crate::support::TempDirGuard::new("tilted-cap");
    let saved = tmp.path("plate.cadio");
    let plate = tmp.path("plate.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":20,"height":12,"above":4,"below":4}},
            {"id":"doc.replace_face","params":{"id":"f1","face":5,"surface":{"kind":"plane","origin":[0,0,5],"normal":[0.1,0,1]},"sense":"forward"}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    let mut d = Driver::new();
    d.call("doc.open", json!({"path":saved})).unwrap();
    d.call("doc.replace_face", json!({"id":"f1","face":1,"surface":{"kind":"plane","origin":[12,0,0],"normal":[1,0,0]},"sense":"forward"})).unwrap();
    // Thickness is 9 - x/10 across [-10, 12]. Integrate the linear wedge.
    let volume = 22. * 12. * 8.9;
    let actual = d
        .session()
        .document_feature("f1")
        .unwrap()
        .volume()
        .unwrap();
    assert!((actual - volume).abs() < 1e-8, "got {actual}");
    let before = d.call("observe.document", json!({})).unwrap().result;
    let undo = d.session().undo_depth();
    d.call("doc.set_params", json!({"id":"f1","params":{"width":22}}))
        .expect_err("resizing the rectangle would discard the tilted cap");
    assert_eq!(d.session().undo_depth(), undo);
    assert_eq!(
        d.call("observe.document", json!({})).unwrap().result,
        before
    );
    d.call("doc.export_step", json!({"id":"f1","path":plate}))
        .unwrap();
    let shift = 22. * 22. / (12. * 10. * 8.9);
    check_transfer(
        &plate,
        &[
            "6",
            &volume.to_string(),
            &(1. - shift).to_string(),
            "0",
            &(0.45 + shift / 20.).to_string(),
        ],
    );
}

#[test]
fn an_arc_sided_sweep_keeps_its_edited_cap_on_resize_and_reopen() {
    use cadio_app::session::driver::Driver;
    let tmp = crate::support::TempDirGuard::new("edited-slot");
    let file = tmp.path("slot.step");
    let saved = tmp.path("slot.cadio");
    let mut driver = Driver::new();
    driver
        .call(
            "doc.create_slot",
            json!({"width":10,"length":30,"height":6}),
        )
        .unwrap();
    let body = driver
        .session()
        .document_feature("f1")
        .unwrap()
        .body
        .as_deref()
        .unwrap();
    let cap = cadio_kernel::direct::support_planes(body)
        .find(|(_, p)| p.normal.z > 0.99)
        .unwrap()
        .0
        .value();
    driver
        .call(
            "doc.offset_faces",
            json!({"id":"f1","faces":[cap],"distance":2}),
        )
        .unwrap();
    driver
        .call("doc.set_params", json!({"id":"f1","params":{"length":40}}))
        .unwrap();
    let area = 300. + std::f64::consts::PI * 25.;
    let volume = driver
        .session()
        .document_feature("f1")
        .unwrap()
        .volume()
        .unwrap();
    assert!((volume - area * 8.).abs() < 1e-8, "{volume}");
    let depth = driver.session().undo_depth();
    let err = driver
        .call("doc.set_params", json!({"id":"f1","params":{"plane":"xz"}}))
        .unwrap_err();
    assert!(err.to_string().contains("support"), "{err}");
    assert_eq!(depth, driver.session().undo_depth());
    driver.call("doc.save", json!({"path":saved})).unwrap();
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"height":8}}},
            {"id":"doc.export_step","params":{"id":"f1","path":file}}
        ]),
    );
    check_transfer(&file, &["6", &(area * 10.).to_string(), "0", "0", "1"]);
}
