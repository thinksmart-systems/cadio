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
