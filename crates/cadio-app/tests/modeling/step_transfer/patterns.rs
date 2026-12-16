use super::{check_transfer, run_plan};
use crate::support::TempDirGuard;
use serde_json::{Value, json};

#[test]
fn circular_pattern_rotates_the_seed_once_about_an_offset_axis() {
    check_pattern(
        "doc.pattern_circular",
        json!({"axis":[0,0,1],"origin":[10,0,0]}),
        |x| {
            [
                (x, 0., 30.),
                (10., x - 10., 120.),
                (20. - x, 0., 210.),
                (10., 10. - x, 300.),
            ]
        },
    );
}

#[test]
fn linear_pattern_translates_the_seed_without_losing_its_pose() {
    check_pattern(
        "doc.pattern_linear",
        json!({"direction":[0,1,0],"spacing":15,"offset":[5,-2,0]}),
        |x| [-2., 13., 28., 43.].map(|y| (x + 5., y, 30.)),
    );
}

fn check_pattern(command: &str, mut params: Value, expected: fn(f64) -> [(f64, f64, f64); 4]) {
    for seed in ["doc.place", "doc.occurrence"] {
        let tmp = TempDirGuard::new("step-placed-pattern");
        let output = tmp.path("pattern.step");
        let doc = tmp.path("pattern.cadio");
        let (target, id) = if seed == "doc.place" {
            (json!({"id":"f1","x":40,"spin":30}), "f1")
        } else {
            (json!({"definition":"f1","x":40,"spin":30}), "f2")
        };
        params["definition"] = json!(id);
        params["count"] = json!(4);
        let observed = run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.create_body","params":{"width":10,"height":6,"below":2,"above":2}},
                {"id":seed,"params":target},
                {"id":"doc.set_parameter","params":{"name":"seed_x","expr":"40"}},
                {"id":"doc.bind_parameter","params":{"target":"h2.x","expr":"seed_x"}},
                {"id":command,"params":params},
                {"id":"doc.save","params":{"path":doc}},
                {"id":"doc.open","params":{"path":doc}},
                {"id":"observe.rust_dsl","params":{}},
                {"id":"doc.export_step","params":{"path":output}}
            ]),
        );
        let rust = &observed["steps"][7]["result"];
        assert_eq!(rust["complete"], true, "{rust}");
        let replay = tmp.path("replay.step");
        let edited = tmp.path("edited.step");
        run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.apply_rust_dsl","params":{"source":rust["source"]}},
                {"id":"doc.save","params":{"path":doc}},
                {"id":"doc.open","params":{"path":doc}},
                {"id":"doc.export_step","params":{"path":replay}},
                {"id":"doc.set_parameter","params":{"name":"seed_x","expr":"46"}},
                {"id":"doc.export_step","params":{"path":edited}}
            ]),
        );
        for (output, seed_x) in [(output, 40.), (replay, 40.), (edited, 46.)] {
            let assembly = cadio_exchange::read_assembly(&output).unwrap();
            assert_eq!(assembly.instances.len(), 4);
            let mut args = vec!["24".to_owned(), "960".to_owned()];
            for (x, y, angle) in expected(seed_x) {
                let found = assembly.instances.iter().any(|instance| {
                    let p = instance.placement;
                    (p.x - x).hypot(p.y - y) < 1e-8
                        && p.z.abs() < 1e-8
                        && (p.spin - angle).to_radians().cos() > 1. - 1e-12
                });
                assert!(
                    found,
                    "{seed} lost the placement at ({x}, {y}) rotated {angle} degrees"
                );
                args.extend([x, y, 0.].map(|v| v.to_string()));
            }
            check_transfer(
                &output,
                &args.iter().map(String::as_str).collect::<Vec<_>>(),
            );
        }
    }
}
