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
    let place_body = json!({"id":"doc.place","params":{"id":"f1","x":40,"spin":30}});
    let instance = json!({"id":"doc.occurrence","params":{"definition":"f1","x":40,"spin":30}});
    let move_instance = json!({"id":"doc.place","params":{"id":"f2","x":40,"spin":30}});
    for (id, seed) in [
        ("f1", vec![place_body]),
        ("f2", vec![instance]),
        (
            "f2",
            vec![
                json!({"id":"doc.occurrence","params":{"definition":"f1","x":7}}),
                move_instance,
            ],
        ),
    ] {
        let tmp = TempDirGuard::new("step-placed-pattern");
        let output = tmp.path("pattern.step");
        let doc = tmp.path("pattern.cadio");
        params["definition"] = json!(id);
        params["count"] = json!(4);
        let mut steps = vec![
            json!({"id":"doc.create_body","params":{"width":10,"height":6,"below":2,"above":2}}),
        ];
        steps.extend(seed);
        let target = format!("h{}.x", steps.len());
        steps.extend([
            json!({"id":"doc.set_parameter","params":{"name":"seed_x","expr":"40"}}),
            json!({"id":"doc.bind_parameter","params":{"target":target,"expr":"seed_x"}}),
            json!({"id":command,"params":params}),
            json!({"id":"doc.save","params":{"path":doc}}),
            json!({"id":"doc.open","params":{"path":doc}}),
            json!({"id":"observe.rust_dsl","params":{}}),
            json!({"id":"doc.export_step","params":{"path":output}}),
        ]);
        let lift = steps.len() - 2;
        let observed = run_plan(&tmp.path(""), Value::Array(steps));
        let rust = &observed["steps"][lift]["result"];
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
                    "{target} lost the placement at ({x}, {y}) rotated {angle} degrees"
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

#[test]
fn moving_a_copy_owned_by_an_array_is_not_a_complete_part_lift() {
    let tmp = TempDirGuard::new("moved-array-copy");
    let observed = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":3,"height":5,"below":2,"above":2}},
            {"id":"doc.pattern_linear","params":{"definition":"f1","direction":[1,0,0],"spacing":14,"count":2}},
            {"id":"doc.place","params":{"id":"f2","x":31}},
            {"id":"observe.rust_dsl","params":{}}
        ]),
    );
    let lift = &observed["steps"][3]["result"];
    assert_eq!(lift["complete"], false);
    assert_eq!(lift["unlifted"][0]["command"], "doc.place");
    assert!(
        lift["unlifted"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("f2")
    );
}

#[test]
fn pattern_lengths_in_other_units_keep_the_seed_in_document_units() {
    check_pattern(
        "doc.pattern_linear",
        json!({"direction":[0,1,0],"spacing":0.5,"offset":[1,-1,0],"unit":"in"}),
        |x| [-25.4, -12.7, 0., 12.7].map(|y| (x + 25.4, y, 30.)),
    );
    check_pattern(
        "doc.pattern_circular",
        json!({"axis":[0,0,1],"origin":[2,0,0],"unit":"cm"}),
        |x| {
            [
                (x, 0., 30.),
                (20., x - 20., 120.),
                (40. - x, 0., 210.),
                (20., 20. - x, 300.),
            ]
        },
    );
}

#[test]
fn source_edits_keep_the_physical_pitch_in_the_open_documents_units() {
    // The conversion factor and the user's value can independently need more
    // than four decimal places. Check both in physical units after reopening.
    for (unit, mm, stated, pitch, expected_mm) in [
        ("in", 25.4_f64, "mm", 254., 254.),
        ("cm", 10., "mm", 254., 254.),
        ("mm", 1., "in", 0.123456789, 3.1358024406),
    ] {
        let tmp = TempDirGuard::new("unit-pitch");
        let start = tmp.path("start.cadio");
        let doc = tmp.path("design.cadio");
        let step = tmp.path("edited.step");
        std::fs::write(
            &start,
            format!("# cadio-document 2\n! id mount\n! name Mount\n! units {unit}\n"),
        )
        .unwrap();
        let observed = run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.open","params":{"path":start}},
                {"id":"doc.create_body","params":{"width":1,"height":2,"above":0.125,"below":0.125}},
                {"id":"doc.pattern_linear","params":{"definition":"f1","direction":[1,0,0],"unit":stated,"spacing":pitch,"count":3}},
                {"id":"doc.save","params":{"path":doc}},
                {"id":"observe.rust_dsl","params":{}}
            ]),
        );
        let lifted = &observed["steps"][4]["result"];
        assert_eq!(lifted["complete"], true);
        run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.open","params":{"path":doc}},
                {"id":"doc.apply_rust_dsl","params":{"source":lifted["source"]}},
                {"id":"doc.save","params":{"path":doc}},
                {"id":"doc.open","params":{"path":doc}},
                {"id":"doc.export_step","params":{"path":step}}
            ]),
        );
        let assembly = cadio_exchange::read_assembly(&step).unwrap();
        assert_eq!(assembly.unit.as_str(), unit);
        assert_eq!(assembly.instances.len(), 3);
        let mut args = vec!["18".to_owned(), (1.5 * mm.powi(3)).to_string()];
        for x in [0., expected_mm, 2. * expected_mm] {
            assert!(
                assembly
                    .instances
                    .iter()
                    .any(|part| (part.placement.x * mm - x).abs() < 1e-9),
                "{unit} lost the instance at {x} mm"
            );
            args.extend([x, 0., 0.].map(|v| v.to_string()));
        }
        check_transfer(&step, &args.iter().map(String::as_str).collect::<Vec<_>>());
    }
}
