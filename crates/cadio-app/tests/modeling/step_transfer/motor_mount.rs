//! The plate, its placed copy, the projected rib and the drawing share one program.
use super::{check_transfer, run_plan};
use crate::support::TempDirGuard;
use cadio_app::session::driver::Driver;
use serde_json::json;

#[test]
fn the_placed_motor_mount_and_its_drawing_follow_a_bound_hole_through_undo() {
    let dir = TempDirGuard::new("motor-mount");
    let file = dir.path("mount.cadio");
    let mut driver = Driver::new();
    for (command, args) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        ),
        ("doc.fillet", json!({"id":"f1","radius":3})),
        ("doc.create_cylinder", json!({"radius":4,"height":20})),
        ("doc.place", json!({"id":"f2","x":15})),
        ("doc.cut", json!({"target":"f1","tool":"f2"})),
        ("doc.set_parameter", json!({"name":"bore","expr":"8"})),
        (
            "doc.bind_parameter",
            json!({"target":"h3.radius","expr":"bore / 2"}),
        ),
        ("doc.set_parameter", json!({"name":"span","expr":"60"})),
        (
            "doc.bind_parameter",
            json!({"target":"h1.width","expr":"span"}),
        ),
    ] {
        driver.call(command, args).unwrap();
    }
    let body = driver
        .session()
        .document_feature("f3")
        .unwrap()
        .body
        .as_ref()
        .unwrap();
    let edge = body
        .edges
        .iter()
        .find(|edge| {
            let [a, b] = edge.vertices.map(|id| body.vertex(id).unwrap().point);
            a.y == -18. && b.y == -18. && a.z == 4. && b.z == 4. && a.x < b.x
        })
        .unwrap()
        .id
        .value();
    let side = body.shells[0].faces.iter().find(|face| {
        matches!(body.surface(face.surface), Some(cadio_model::SurfaceDef::Plane {normal, ..}) if normal.x>0.99)
    }).unwrap().id.value();
    for (command, args) in [
        (
            "doc.create_profile",
            json!({"points":[[-27,-18],[27,-18],[-27,-13]],"below":1,"above":1,
            "projections":[{"entity":"f3","edge":edge,"vertices":[0,1]}]}),
        ),
        ("doc.occurrence", json!({"definition":"f3","x":80})),
        (
            "doc.create_drawing_sheet",
            json!({"name":"sheet","size":"a4"}),
        ),
        (
            "doc.add_drawing_view",
            json!({"sheet":"sheet","view":"aux","kind":"auxiliary","view_direction_mm":[1,2,3]}),
        ),
        (
            "doc.add_drawing_annotation",
            json!({"sheet":"sheet","view":"aux","body":"f5","kind":"diameter"}),
        ),
        (
            "doc.offset_faces",
            json!({"id":"f3","faces":[side],"distance":1}),
        ),
        ("doc.set_parameter", json!({"name":"span","expr":"70"})),
        ("doc.save", json!({"path":file})),
    ] {
        driver.call(command, args).unwrap();
    }
    let mut steps = vec![json!({"id":"doc.open","params":{"path":file}})];
    for (name, action) in [
        ("initial", None),
        (
            "larger",
            Some(json!({"id":"doc.set_parameter","params":{"name":"bore","expr":"10"}})),
        ),
        ("undo", Some(json!({"id":"doc.undo","params":{}}))),
        ("redo", Some(json!({"id":"doc.redo","params":{}}))),
    ] {
        steps.extend(action);
        steps.push(
            json!({"id":"doc.export_step","params":{"path":dir.path(&format!("{name}.step"))}}),
        );
        steps.push(json!({"id":"doc.export_drawing_sheet","params":{"sheet":"sheet","path":dir.path(&format!("{name}.svg"))}}));
    }
    run_plan(&dir.path(""), json!(steps));
    let pi = std::f64::consts::PI;
    let stock = 8. * (71. * 36. - (4. - pi) * 9.);
    // The projected base spans 65 mm. The triangular rib is 5 mm high and 2 mm thick.
    for (name, again, diameter) in [("initial", "undo", 8), ("larger", "redo", 10)] {
        let step = dir.path(&format!("{name}.step"));
        let svg = std::fs::read_to_string(dir.path(&format!("{name}.svg"))).unwrap();
        assert!(svg.contains(&format!("Ø{diameter}.00")));
        let bore = 2. * pi * f64::from(diameter).powi(2);
        let x = 80. + (0.5 * stock - 15. * bore) / (stock - bore);
        check_transfer(
            &step,
            &[
                "16",
                &(stock - bore + 325.).to_string(),
                &x.to_string(),
                "0",
                "0",
                &(-26.0f64 / 3.).to_string(),
                &(-49.0f64 / 3.).to_string(),
                "0",
            ],
        );
        for suffix in ["svg", "step"] {
            let read = |label| std::fs::read(dir.path(&format!("{label}.{suffix}"))).unwrap();
            assert!(read(name) == read(again), "{again}.{suffix} changed");
        }
    }
}

#[test]
fn bound_edit_reuses_the_unchanged_motor_parts_without_reusing_the_old_cut() {
    use std::sync::Arc;
    let dir = TempDirGuard::new("parameter-reuse");
    let file = dir.path("plate.cadio");
    let mut d = Driver::new();
    for (command, params) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        ),
        ("doc.create_cylinder", json!({"radius":4,"height":20})),
        ("doc.place", json!({"id":"f2","x":15})),
        ("doc.cut", json!({"target":"f1","tool":"f2"})),
        (
            "doc.create_slot",
            json!({"length":40,"width":8,"height":20}),
        ),
        ("doc.set_parameter", json!({"name":"bore","expr":"8"})),
        (
            "doc.bind_parameter",
            json!({"target":"h2.radius","expr":"bore / 2"}),
        ),
        ("doc.save", json!({"path":file})),
    ] {
        d.call(command, params).unwrap();
    }
    let mut d = Driver::new();
    d.call("doc.open", json!({"path":file})).unwrap();
    let bodies = |d: &Driver| {
        d.session()
            .features()
            .iter()
            .map(|f| f.body.clone().unwrap())
            .collect::<Vec<_>>()
    };
    let original = bodies(&d);
    for diameter in [10, 12] {
        d.call(
            "doc.set_parameter",
            json!({"name":"bore","expr":diameter.to_string()}),
        )
        .unwrap();
        let now = bodies(&d);
        assert_eq!(
            original
                .iter()
                .zip(&now)
                .map(|(a, b)| Arc::ptr_eq(a, b))
                .collect::<Vec<_>>(),
            [true, false, false, true]
        );
        let out = dir.path(&format!("cut-{diameter}.step"));
        d.call("doc.export_step", json!({"id":"f3","path":out}))
            .unwrap();
        let removed = std::f64::consts::PI * (diameter as f64 / 2.).powi(2) * 8.;
        let volume = 60. * 36. * 8. - removed;
        super::checked_step_solid(&out, 7, volume, -15. * removed / volume);
    }
    let before = d.session().revision();
    d.call("doc.set_parameter", json!({"name":"bore","expr":"-1"}))
        .unwrap_err();
    assert_eq!(before, d.session().revision());
    d.call("edit.undo", json!({})).unwrap();
    assert_eq!(d.session().evaluated_parameters()["bore"], 10.);
}

#[test]
fn bound_edit_reuses_no_plate_from_a_moved_datum_with_the_same_name() {
    let mut d = Driver::new();
    for (command, params) in [
        (
            "doc.create_datum_plane",
            json!({"name":"Motor","plane":"xy","offset":3}),
        ),
        (
            "doc.create_body",
            json!({"plane":"Motor","width":20,"height":8,"below":1,"above":1}),
        ),
        ("doc.set_parameter", json!({"name":"standOff","expr":"3"})),
        (
            "doc.bind_parameter",
            json!({"target":"h1.offset","expr":"standOff"}),
        ),
        ("doc.set_parameter", json!({"name":"standOff","expr":"9"})),
    ] {
        d.call(command, params).unwrap();
    }
    let dir = TempDirGuard::new("motor-datum");
    let out = dir.path("plate.step");
    d.call("doc.export_step", json!({"path":out,"id":"f2"}))
        .unwrap();
    check_transfer(&out, &["6", "320", "0", "0", "9"]);
}

#[test]
fn a_motor_variant_can_only_override_declared_inputs() {
    let dir = TempDirGuard::new("motor-variant");
    let source = dir.path("mount.cadio");
    let mut d = Driver::new();
    for (cmd, params) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        ),
        ("doc.set_parameter", json!({"name":"span","expr":"60"})),
        ("doc.set_parameter", json!({"name":"reserve","expr":"1"})),
        (
            "doc.bind_parameter",
            json!({"target":"h1.width","expr":"span"}),
        ),
        (
            "doc.set_configuration",
            json!({"name":"wide","parameters":{"span":70,"reserve":2}}),
        ),
        ("doc.save", json!({"path":source})),
    ] {
        d.call(cmd, params).unwrap();
    }
    let typo = std::fs::read_to_string(&source)
        .unwrap()
        .replace("span=70", "spam=70");
    let baseline = (d.session().revision(), d.session().undo_depth());
    for (cmd, params) in [
        (
            "doc.set_configuration",
            json!({"name":"wide","parameters":{"spam":70}}),
        ),
        ("doc.remove_parameter", json!({"name":"reserve"})),
        ("doc.load_text", json!({"text":typo})),
    ] {
        let error = d.call(cmd, params).unwrap_err().to_string();
        assert!(error.contains("wide"), "{error}");
        assert_eq!((d.session().revision(), d.session().undo_depth()), baseline);
    }
    d.call("doc.activate_configuration", json!({"name":"wide"}))
        .unwrap();
    d.call("doc.set_parameter", json!({"name":"span","expr":"span+1"}))
        .unwrap_err();
    for (name, volume) in [("wide", "20160"), ("base", "17280")] {
        let out = dir.path(&format!("{name}.step"));
        d.call("doc.export_step", json!({"path":out})).unwrap();
        assert_eq!(
            d.session().features()[0].volume(),
            Some(volume.parse().unwrap())
        );
        check_transfer(&out, &["6", volume, "0", "0", "0"]);
        if name == "wide" {
            d.call("edit.undo", json!({})).unwrap();
        }
    }
}

#[test]
fn one_motor_plate_file_can_supply_two_distinct_sizes_to_an_assembly() {
    let dir = TempDirGuard::new("motor-assembly-variants");
    let plate = dir.path("plate.cadio");
    let root = dir.path("frame.cadio");
    let mut child = Driver::new();
    for (cmd, params) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        ),
        ("doc.set_parameter", json!({"name":"span","expr":"60"})),
        (
            "doc.bind_parameter",
            json!({"target":"h1.width","expr":"span"}),
        ),
        (
            "doc.set_configuration",
            json!({"name":"wide","parameters":{"span":70}}),
        ),
        (
            "doc.set_configuration",
            json!({"name":"standard","parameters":{}}),
        ),
        ("doc.activate_configuration", json!({"name":"standard"})),
        ("doc.save", json!({"path":plate})),
    ] {
        child.call(cmd, params).unwrap();
    }
    let mut d = Driver::new();
    for (cmd, params) in [
        ("doc.save", json!({"path":root})),
        (
            "doc.link_component",
            json!({"path":"plate.cadio","definition":"left","place":true}),
        ),
        (
            "doc.link_component",
            json!({"path":"plate.cadio","definition":"right","configuration":"wide","place":true,"x":80}),
        ),
        ("doc.save", json!({"path":root})),
        ("doc.open", json!({"path":root})),
    ] {
        d.call(cmd, params).unwrap();
    }
    for width in [70, 72] {
        let bill = d.call("observe.bom", json!({})).unwrap().result;
        assert_eq!(bill.as_array().unwrap().len(), 2);
        let expected = f64::from(width * 36 * 8);
        assert_eq!(bill[0]["volume"], 17280.);
        assert_eq!(bill[1]["volume"], expected);
        assert_eq!(bill[1]["source_configuration"], "wide");
        let out = dir.path(&format!("frame-{width}.step"));
        d.call("doc.export_step", json!({"path":out})).unwrap();
        check_transfer(
            &out,
            &[
                "12",
                &(17280. + expected).to_string(),
                "0",
                "0",
                "0",
                "80",
                "0",
                "0",
            ],
        );
        if width == 70 {
            child
                .call(
                    "doc.set_configuration",
                    json!({"name":"wide","parameters":{"span":72}}),
                )
                .unwrap();
            child.call("doc.save", json!({"path":plate})).unwrap();
            d.call("doc.reload_links", json!({})).unwrap();
        }
    }
    child
        .call("doc.set_parameter", json!({"name":"span","expr":"62"}))
        .unwrap();
    child
        .call("doc.remove_configuration", json!({"name":"wide"}))
        .unwrap();
    child.call("doc.save", json!({"path":plate})).unwrap();
    let before = (d.session().revision(), d.session().undo_depth());
    let error = d.call("doc.reload_links", json!({})).unwrap_err();
    assert!(error.to_string().contains("wide"), "{error}");
    assert_eq!((d.session().revision(), d.session().undo_depth()), before);
    let bill = d.call("observe.bom", json!({})).unwrap().result;
    assert_eq!(bill[0]["volume"], 17280.);
    assert_eq!(bill[1]["volume"], 20736.);
    d.call("edit.undo", json!({})).unwrap();
    assert_eq!(
        d.call("observe.bom", json!({})).unwrap().result[1]["volume"],
        20160.
    );
}

#[test]
fn gallery_mount_keeps_the_base_seated_in_both_sizes_without_hiding_bolt_clashes() {
    let dir = TempDirGuard::new("mount-seat");
    let source = dir.path("mount.cadio");
    std::fs::write(
        &source,
        include_str!("../../../../../examples/gallery/nema17_mount.cadio"),
    )
    .unwrap();
    let saved = dir.path("saved.cadio");
    for (size, width, thickness) in [("standard", 42.3, 5.), ("heavy_duty", 46., 8.)] {
        let step = dir.path(&format!("{size}.step"));
        let result = run_plan(
            &dir.path(""),
            json!([
                {"id":"doc.open","params":{"path":source}},
                {"id":"doc.activate_configuration","params":{"name":size}},
                {"id":"doc.save","params":{"path":saved}},
                {"id":"doc.open","params":{"path":saved}},
                {"id":"observe.lint","params":{"include_contacts":true}},
                {"id":"doc.export_step","params":{"path":step}}
            ]),
        );
        let lint = &result["steps"][4]["result"];
        let pairs = lint["contacts"].as_array().unwrap();
        let base = pairs
            .iter()
            .find(|p| p["a"] == "f1" && p["b"] == "f2")
            .unwrap();
        assert_eq!(base["state"], "CONTACT", "{size}: {base}");
        assert_eq!(lint["clean"], false);
        let clashes: Vec<_> = pairs
            .iter()
            .filter(|p| p["state"] == "INTERSECTING")
            .map(|p| (p["a"].as_str().unwrap(), p["b"].as_str().unwrap()))
            .collect();
        for bolt in ["f4", "f5", "f6", "f7"] {
            assert!(clashes.contains(&("f1", bolt)), "{size}: {clashes:?}");
        }
        assert_eq!(clashes.len(), 4);
        let pi = std::f64::consts::PI;
        let volume = (width * width - pi * 11. * 11.) * thickness
            + 42.3 * 42.3 * 6.
            + 4. * pi * 1.5 * 1.5 * 10.;
        let base_y = -(width + 6.) / 2.;
        let base_z = (thickness - 42.3) / 2.;
        let mut args = vec!["25".to_owned(), volume.to_string()];
        for center in [
            [0., 0., 0.],
            [0., base_y, base_z],
            [15.5, 15.5, 0.],
            [-15.5, 15.5, 0.],
            [-15.5, -15.5, 0.],
            [15.5, -15.5, 0.],
        ] {
            args.extend(center.map(|v| v.to_string()));
        }
        check_transfer(&step, &args.iter().map(String::as_str).collect::<Vec<_>>());
    }
}
