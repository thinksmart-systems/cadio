use super::{checked_step_solid, run_plan};
use serde_json::json;
use std::f64::consts::PI;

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
