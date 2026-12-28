use super::{assert_product_solid, check_transfer, checked_step_solid, run_plan};
use serde_json::json;
use std::f64::consts::PI;

#[test]
fn one_placed_body_exports_in_world_coordinates_unless_named() {
    let tmp = super::super::support::TempDirGuard::new("placed-single");
    let source = tmp.path("placed.cadio");
    let document = tmp.path("document.step");
    let local = tmp.path("local.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":20,"height":10,"below":1,"above":5}},
            {"id":"doc.place","params":{"id":"f1","x":30,"y":12,"z":-7,"spin":90,"tilt":90}},
            {"id":"doc.save","params":{"path":source}}
        ]),
    );
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":source}},
            {"id":"doc.export_step","params":{"path":document}},
            {"id":"doc.export_step","params":{"path":local,"id":"f1"}}
        ]),
    );

    // After spin then tilt the stock's original Z offset points along -Y.
    for (file, center, spans) in [
        (local, [0., 0., 2.], [20., 10., 6.]),
        (document, [30., 10., -7.], [10., 6., 20.]),
    ] {
        assert_product_solid(&file);
        let (body, _) = cadio_exchange::read_step(&file).unwrap();
        let [lo, hi] = cadio_kernel::facts::compile_body_facts(&body, Default::default()).bounds;
        for i in 0..3 {
            assert!(
                ((lo[i] + hi[i]) / 2. - center[i]).abs() < 1e-8,
                "{file:?} {lo:?} {hi:?}"
            );
            assert!((hi[i] - lo[i] - spans[i]).abs() < 1e-8);
        }
        let [x, y, z] = center.map(|v| v.to_string());
        check_transfer(&file, &["6", "1200", &x, &y, &z]);
    }
}

#[test]
fn only_a_surviving_occurrence_requires_an_assembly_root() {
    let tmp = super::super::support::TempDirGuard::new("step-cut-instance");
    let saved = tmp.path("cut.cadio");
    let part = tmp.path("cut.step");
    let assembly = tmp.path("instance.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":20,"height":10,"below":2,"above":2}},
            {"id":"doc.create_cylinder","params":{"radius":1,"height":6}},
            {"id":"doc.occurrence","params":{"definition":"f2","x":3}},
            {"id":"doc.boolean","params":{"a":"f1","b":"f3","operation":"difference"}},
            {"id":"doc.place","params":{"id":"f4","x":20}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.export_step","params":{"path":part}},
            {"id":"doc.occurrence","params":{"definition":"f4","x":42}},
            {"id":"doc.export_step","params":{"path":assembly}}
        ]),
    );

    // The cutter was consumed. Its off-centre bore is part of the remaining plate.
    assert_product_solid(&part);
    let volume = 800. - 4. * PI;
    let body = checked_step_solid(&part, 7, volume, 20. - 12. * PI / volume);
    let [lo, hi] = cadio_kernel::facts::compile_body_facts(&body, Default::default()).bounds;
    assert!((lo[0] - 10.).abs() < 1e-8 && (hi[0] - 30.).abs() < 1e-8);

    let model = cadio_exchange::read_assembly(&assembly).unwrap();
    assert_eq!(model.instances.len(), 1);
    assert!((model.instances[0].placement.x - 42.).abs() < 1e-8);
}

#[test]
fn drilled_rounds_follow_the_sketch_axis_when_the_plate_is_resized() {
    for plane in ["xz", "yz"] {
        let tmp = super::super::support::TempDirGuard::new("oriented-rounds");
        let file = tmp.path("rounds.step");
        run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.create_body","params":{"plane":plane,"width":20,"height":14,"below":5,"above":5}},
                {"id":"doc.fillet","params":{"id":"f1","radius":2}},
                {"id":"doc.cut_hole","params":{"id":"f1","radius":1}},
                {"id":"doc.set_params","params":{"id":"f1","params":{"height":16}}},
                {"id":"doc.export_step","params":{"id":"f1","path":file}}
            ]),
        );
        // Four longitudinal R2 corners run 10 mm. The independent Z bore runs 16 mm.
        checked_step_solid(&file, 11, 3200. - 40. * (4. - PI) - 16. * PI, 0.);
    }
}

#[test]
fn rod_reach_is_measured_from_the_two_z_faces() {
    let tmp = super::super::support::TempDirGuard::new("oriented-rod");
    let file = tmp.path("rod.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"plane":"xz","width":20,"height":16,"below":5,"above":5}},
            {"id":"doc.union_rod","params":{"id":"f1","radius":1,"reach":2}},
            {"id":"doc.export_step","params":{"id":"f1","path":file}}
        ]),
    );
    checked_step_solid(&file, 10, 3200. + 4. * PI, 0.);
}

#[test]
fn selected_rounds_survive_rod_union_resize_and_reopen() {
    let tmp = super::super::support::TempDirGuard::new("rounded-rod");
    let file = tmp.path("rod.step");
    let saved = tmp.path("plate.cadio");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":20,"height":14,"below":5,"above":5}},
            {"id":"doc.fillet","params":{"id":"f1","edges":[0,2],"radius":2}},
            {"id":"doc.union_rod","params":{"id":"f1","radius":1,"reach":2}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"height":16}}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.export_step","params":{"id":"f1","path":file}}
        ]),
    );
    let body = checked_step_solid(&file, 12, 3200. - 20. * (4. - PI) + 4. * PI, 0.);
    // The other diagonal has the same volume and centroid.
    for sign in [-1., 1.] {
        assert!(body.surfaces.iter().any(|surface| matches!(
            surface, cadio_model::SurfaceDef::Cylinder { origin, radius, .. }
            if (radius-2.).abs() < 1e-8
                && (origin.x-sign*8.).abs() < 1e-8
                && (origin.y-sign*6.).abs() < 1e-8
        )));
    }
}

#[test]
fn a_bore_cannot_consume_the_selected_round_or_redirect_it_to_another_corner() {
    use cadio_app::session::driver::Driver;
    let mut driver = Driver::new();
    driver
        .call(
            "doc.create_body",
            json!({"width":20,"height":14,"below":5,"above":5}),
        )
        .unwrap();
    driver
        .call("doc.fillet", json!({"id":"f1","edges":[0],"radius":4}))
        .unwrap();
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let undo = driver.session().undo_depth();
    driver
        .call(
            "doc.cut_hole",
            json!({"id":"f1","radius":1,"hole_x":-8.8,"hole_y":-5.8}),
        )
        .expect_err("bore intersects the selected round");
    assert_eq!(driver.session().undo_depth(), undo);
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );
    driver
        .call(
            "doc.cut_hole",
            json!({"id":"f1","radius":1,"hole_x":8.8,"hole_y":5.8}),
        )
        .expect("opposite corner is still sharp");
}

#[test]
fn a_shell_stays_on_its_placed_stock_through_resize_and_reopen() {
    let tmp = super::super::support::TempDirGuard::new("placed-shell");
    let saved = tmp.path("shell.cadio");
    let step = tmp.path("shell.step");
    let edited = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":20,"height":12,"below":5,"above":5}},
            {"id":"doc.place","params":{"id":"f1","x":31,"y":7,"z":3,"spin":90}},
            {"id":"doc.shell","params":{"id":"f1","open":"top","wall":2}},
            {"id":"observe.facts","params":{}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"width":24}}},
            {"id":"observe.facts","params":{}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    let reopened = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"observe.facts","params":{}},
            {"id":"doc.export_step","params":{"path":step}}
        ]),
    );
    // The stock's width runs along world Y. Hollowing replaces it in the same frame.
    for (op, half_width) in [
        (&edited["steps"][3], 10.0),
        (&edited["steps"][5], 12.0),
        (&reopened["steps"][1], 12.0),
    ] {
        let bodies = op["result"]["bodies"].as_array().unwrap();
        assert_eq!(bodies.len(), 1);
        let bounds: [[f64; 3]; 2] = serde_json::from_value(bodies[0]["bounds"].clone()).unwrap();
        let expected = [[25., 7. - half_width, -2.], [37., 7. + half_width, 8.]];
        for (actual, target) in bounds.iter().flatten().zip(expected.iter().flatten()) {
            assert!((actual - target).abs() < 1e-8, "{bounds:?}");
        }
    }
    // Remove the 20 x 8 x 8 cavity centered at Z=4 from the 24 x 12 x 10 stock.
    super::check_transfer(&step, &["11", "1600", "31", "7", "2.2"]);
    let (body, _) = cadio_exchange::read_step(&step).unwrap();
    cadio_kernel::validate::validate(&body).unwrap();
    assert!((cadio_kernel::mass::volume(&body) - 1600.).abs() < 1e-8);
    let center = cadio_kernel::mass::centroid(&body).unwrap();
    assert!(
        (center.x - 31.).abs() < 1e-8
            && (center.y - 7.).abs() < 1e-8
            && (center.z - 2.2).abs() < 1e-8
    );
}
