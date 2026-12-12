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
