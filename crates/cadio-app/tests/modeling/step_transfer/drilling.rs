use super::{checked_step_solid, run_plan};
use serde_json::json;

#[test]
fn edits_after_drilling_survive_a_plate_and_hole_resize() {
    use cadio_app::session::driver::Driver;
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
        (
            "doc.offset_faces",
            json!({"id":"f1","faces":[4],"distance":2}),
        ),
        (
            "doc.offset_faces",
            json!({"id":"f1","faces":[2],"distance":1}),
        ),
        (
            "doc.move_faces",
            json!({"id":"f1","faces":[2],"translation":[2,0,0]}),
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
