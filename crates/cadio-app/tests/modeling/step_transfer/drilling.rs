use super::{checked_step_solid, run_plan};
use cadio_app::session::driver::Driver;
use serde_json::json;

pub(super) fn right_side(driver: &Driver, id: &str) -> u64 {
    let body = driver
        .session()
        .document_feature(id)
        .unwrap()
        .body
        .as_deref()
        .unwrap();
    cadio_kernel::direct::support_planes(body)
        .find(|(_, p)| p.normal.x > 0.99)
        .expect("right side")
        .0
        .value()
}

#[test]
fn edits_after_drilling_survive_a_plate_and_hole_resize() {
    let tmp = crate::support::TempDirGuard::new("edited-drill");
    let file = tmp.path("resized.step");
    let saved = tmp.path("plate.cadio");
    let mut driver = Driver::new();
    for (command, params) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        ),
        ("doc.fillet", json!({"id":"f1","radius":3})),
        ("doc.cut_hole", json!({"id":"f1","radius":4,"hole_x":10})),
    ] {
        driver.call(command, params).unwrap();
    }
    let side = right_side(&driver, "f1");
    let bore = super::bore_at(&driver, "f1", 10.);
    for (command, params) in [
        (
            "doc.offset_faces",
            json!({"id":"f1","faces":[side],"distance":2}),
        ),
        (
            "doc.offset_faces",
            json!({"id":"f1","faces":[bore],"distance":1}),
        ),
        (
            "doc.move_faces",
            json!({"id":"f1","faces":[bore],"translation":[2,0,0]}),
        ),
    ] {
        driver.call(command, params).unwrap();
    }
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let depth = driver.session().undo_depth();
    driver
        .call("doc.set_params", json!({"id":"f1","params":{"radius":1}}))
        .expect_err("the inward offset would close the bore");
    assert_eq!(driver.session().undo_depth(), depth);
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );
    driver
        .call("doc.set_params", json!({"id":"f1","params":{"width":70}}))
        .unwrap();
    driver.call("doc.save", json!({"path":saved})).unwrap();
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"radius":5}}},
            {"id":"doc.export_step","params":{"id":"f1","path":file}}
        ]),
    );
    let pi = std::f64::consts::PI;
    let plate = (72. * 36. - (4. - pi) * 9.) * 8.;
    let bore = 16. * pi * 8.;
    let volume = plate - bore;
    checked_step_solid(&file, 11, volume, (plate - 12. * bore) / volume);
}

#[test]
fn drilling_and_rounding_use_the_displaced_stock() {
    use std::f64::consts::PI;
    for (radius, drill, faces) in [(0, true, 7), (2, true, 11), (11, false, 10)] {
        let tmp = crate::support::TempDirGuard::new("stock-first");
        let saved = tmp.path("plate.cadio");
        let file = tmp.path("rebuilt.step");
        let fillet = json!({"id":"doc.fillet","params":{"id":"f1","radius":radius}});
        let mut steps = vec![
            json!({"id":"doc.create_body","params":{"width":20,"height":36,"below":4,"above":4}}),
        ];
        let rounded = drill && radius > 0;
        if rounded {
            steps.push(fillet.clone());
        }
        let side = if rounded { 2 } else { 1 };
        steps.push(
            json!({"id":"doc.offset_faces","params":{"id":"f1","faces":[side],"distance":10}}),
        );
        steps.push(if drill {
            json!({"id":"doc.cut_hole","params":{"id":"f1","radius":1,"hole_x":15}})
        } else {
            fillet
        });
        steps.push(json!({"id":"doc.save","params":{"path":saved}}));
        run_plan(&tmp.path(""), json!(steps));
        run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.open","params":{"path":saved}},
                {"id":"doc.set_params","params":{"id":"f1","params":{"width":24}}},
                {"id":"doc.export_step","params":{"id":"f1","path":file}}
            ]),
        );
        let bore = if drill { PI } else { 0. };
        let area = 34. * 36. - (4. - PI) * f64::from(radius * radius) - bore;
        let x = 5. - 10. * bore / area;
        checked_step_solid(&file, faces, area * 8., x);
    }
}

#[test]
fn top_round_tracks_the_source_segment_after_side_and_cap_displacement() {
    let tmp = crate::support::TempDirGuard::new("top-after-edit");
    let saved = tmp.path("plate.cadio");
    let file = tmp.path("top.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":20,"height":36,"below":4,"above":4}},
            {"id":"doc.offset_faces","params":{"id":"f1","faces":[1],"distance":10}},
            {"id":"doc.offset_faces","params":{"id":"f1","faces":[5],"distance":2}},
            {"id":"doc.fillet_top","params":{"id":"f1","segment":0,"radius":2}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"width":24}}},
            {"id":"doc.export_step","params":{"id":"f1","path":file}}
        ]),
    );
    let body = cadio_exchange::read_step(&file).unwrap().0;
    cadio_kernel::validate::validate(&body).unwrap();
    let expected = 34. * (36. * 10. - (4. - std::f64::consts::PI));
    assert!((cadio_kernel::mass::volume(&body) - expected).abs() < 1e-8);
    assert!(body.surfaces.iter().any(|s| matches!(s,
        cadio_model::SurfaceDef::Cylinder {origin, radius,..} if (origin.y+16.).abs()<1e-8 && (origin.z-4.).abs()<1e-8 && (radius-2.).abs()<1e-8)));
}

#[test]
fn a_bore_offset_requires_a_surviving_cylinder_at_the_drilling_step() {
    use cadio_app::session::driver::Driver;
    let mut driver = Driver::new();
    for (command, args) in [
        (
            "doc.create_body",
            json!({"width":20,"height":36,"below":4,"above":4}),
        ),
        ("doc.cut_hole", json!({"id":"f1","radius":4})),
    ] {
        driver.call(command, args).unwrap();
    }
    let bore = super::bore_at(&driver, "f1", 0.);
    driver
        .call(
            "doc.offset_faces",
            json!({"id":"f1","faces":[bore],"distance":2}),
        )
        .unwrap();
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let depth = driver.session().undo_depth();
    driver
        .call("doc.set_params", json!({"id":"f1","params":{"radius":11}}))
        .expect_err("a 22 mm drill would cut both sides away before the wall offset");
    assert_eq!(driver.session().undo_depth(), depth);
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );
    driver
        .call("doc.set_params", json!({"id":"f1","params":{"radius":9}}))
        .unwrap();
    let stock = driver.session().document_feature("f1").unwrap();
    assert!((stock.volume().unwrap() - (720. - 49. * std::f64::consts::PI) * 8.).abs() < 1e-8);
}

#[test]
fn overlapping_cuts_rebuild_from_disjoint_drills_and_reopen_as_one_opening() {
    let tmp = crate::support::TempDirGuard::new("overlapping-drills");
    let file = tmp.path("plate.cadio");
    let step = tmp.path("plate.step");
    let mut driver = Driver::new();
    for (command, params) in [
        (
            "doc.create_body",
            json!({"width":20,"height":16,"below":3,"above":3}),
        ),
        ("doc.create_cylinder", json!({"radius":2,"height":10})),
        ("doc.place", json!({"id":"f2","x":-1})),
        ("doc.cut", json!({"target":"f1","tool":"f2"})),
        ("doc.create_cylinder", json!({"radius":2,"height":10})),
        ("doc.place", json!({"id":"f4","x":5})),
        ("doc.cut", json!({"target":"f3","tool":"f4"})),
    ] {
        driver.call(command, params).unwrap();
    }
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let depth = driver.session().undo_depth();
    let err = driver
        .call("doc.place", json!({"id":"f4","x":3}))
        .expect_err("zero web");
    assert!(err.to_string().contains("tangent"), "{err}");
    assert_eq!(driver.session().undo_depth(), depth);
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );
    driver.call("doc.place", json!({"id":"f4","x":1})).unwrap();
    driver.call("doc.save", json!({"path":file})).unwrap();
    let mut opened = Driver::new();
    opened.call("doc.open", json!({"path":file})).unwrap();
    opened
        .call("doc.export_step", json!({"id":"f5", "path":step}))
        .unwrap();
    // Two 120-degree sectors minus their triangles give the double-counted lens.
    let overlap = 8. * std::f64::consts::PI / 3. - 2. * 3f64.sqrt();
    let expected = 1920. - 6. * (8. * std::f64::consts::PI - overlap);
    super::checked_step_solid(&step, 8, expected, 0.);
}

#[test]
fn centred_cross_drills_share_their_seam_in_the_project_and_the_mesh() {
    let tmp = crate::support::TempDirGuard::new("centred-drills");
    for angle in [90_f64, 75.] {
        let path = tmp.path(&format!("bore-{angle}.3mf"));
        let project = tmp.path(&format!("bore-{angle}.cadio"));
        let mut driver = Driver::new();
        for (id, params) in [
            (
                "doc.create_body",
                json!({"width":40,"height":40,"above":20,"below":20}),
            ),
            ("doc.create_cylinder", json!({"radius":5,"height":100})),
            ("doc.place", json!({"id":"f2","x":0})),
            ("doc.cut", json!({"target":"f1","tool":"f2"})),
            ("doc.create_cylinder", json!({"radius":5,"height":100})),
            ("doc.place", json!({"id":"f4","roll":angle})),
            ("doc.cut", json!({"target":"f3","tool":"f4"})),
            ("doc.save", json!({"path":project})),
        ] {
            driver.call(id, params).unwrap();
        }
        let mut opened = Driver::new();
        opened.call("doc.open", json!({"path":project})).unwrap();
        // The common volume integrates 4 (r²-y²) / sin(angle) from -r to r.
        let sine = angle.to_radians().sin();
        let expected =
            64000. - 1000. * std::f64::consts::PI * (1. + 1. / sine) + 16. * 125. / (3. * sine);
        for state in [&driver, &opened] {
            let part = state.session().document_feature("f5").unwrap();
            let actual = part.volume().unwrap();
            assert!(
                (actual - expected).abs() < 1e-4,
                "{angle}: {actual} vs {expected}"
            );
        }
        opened
            .call("doc.export_3mf", json!({"id":"f5","path":path}))
            .unwrap();
        let model = cadio_exchange::read_3mf(&path).unwrap();
        assert_eq!(model.objects.len(), 1);
        let mesh = &model.objects[0].triangles;
        assert!(cadio_kernel::is_closed(mesh));
        let actual = cadio_kernel::mesh_volume(mesh);
        assert!(
            (actual - expected).abs() < 0.2,
            "{angle}: {actual} vs {expected}"
        );
    }
}

#[test]
fn moving_an_oblique_drill_into_a_bore_rebuilds_both_walls_on_reopen() {
    let tmp = crate::support::TempDirGuard::new("crossed-bores");
    let mesh_path = tmp.path("separate.3mf");
    let project = tmp.path("block.cadio");
    let before = tmp.path("separate.step");
    let after = tmp.path("crossed.step");
    let reopened = tmp.path("reopened.step");
    let mut driver = Driver::new();
    for (command, params) in [
        (
            "doc.create_body",
            json!({"width":40,"height":40,"below":20,"above":20}),
        ),
        ("doc.create_cylinder", json!({"radius":3,"height":100})),
        ("doc.place", json!({"id":"f2","x":0})),
        ("doc.cut", json!({"target":"f1","tool":"f2"})),
        ("doc.create_cylinder", json!({"radius":5,"height":100})),
        ("doc.place", json!({"id":"f4","y":9,"roll":75})),
        ("doc.cut", json!({"target":"f3","tool":"f4"})),
        ("doc.export_step", json!({"id":"f5","path":before})),
        ("doc.export_3mf", json!({"id":"f5","path":mesh_path})),
        ("doc.place", json!({"id":"f4","y":4,"roll":75})),
        ("doc.export_step", json!({"id":"f5","path":after})),
        ("doc.save", json!({"path":project})),
    ] {
        driver.call(command, params).unwrap();
    }
    let mut opened = Driver::new();
    opened.call("doc.open", json!({"path":project})).unwrap();
    opened
        .call("doc.export_step", json!({"id":"f5","path":reopened}))
        .unwrap();
    assert_eq!(
        std::fs::read(&after).unwrap(),
        std::fs::read(&reopened).unwrap()
    );
    let volume = |path: &std::path::Path| {
        let (body, _) = cadio_exchange::read_step(path).unwrap();
        cadio_kernel::validate::validate(&body).unwrap();
        cadio_kernel::mass::try_volume(&body).unwrap()
    };
    let sin = 75_f64.to_radians().sin();
    let separate = 64000. - 40. * std::f64::consts::PI * (9. + 25. / sin);
    assert!((volume(&before) - separate).abs() < 1e-6);
    let model = cadio_exchange::read_3mf(&mesh_path).expect("manufacturing mesh");
    assert_eq!(model.objects.len(), 1);
    let mesh = &model.objects[0].triangles;
    assert!(cadio_kernel::is_closed(mesh));
    assert!((cadio_kernel::mesh_volume(mesh) - separate).abs() < 0.2);
    // At ordinate y the common cut is a parallelogram. Integrate
    // 4 sqrt((9-y²)(25-(y-4)²)) / sin(75°) from -1 to 3.
    let overlap = 144.529107;
    let expected = separate + overlap;
    for state in [&driver, &opened] {
        let part = state
            .session()
            .document_feature("f5")
            .unwrap()
            .body
            .as_deref()
            .unwrap();
        let actual = cadio_kernel::mass::try_volume(part).unwrap();
        assert!((actual - expected).abs() < 1e-4, "{actual} vs {expected}");
    }
    assert!((volume(&reopened) - expected).abs() < 1e-4);
}
