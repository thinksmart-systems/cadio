use super::super::support::TempDirGuard;
use super::run_plan;
use serde_json::{Value, json};
use std::fs;

fn swept_plates() -> String {
    // The same planar wall expressed as a linear sweep of a degree-one spline.
    include_str!("../../../../../fixtures/exchange/assembly-two-plates.step").replace(
        "#72=PLANE('',#71);",
        "#800=B_SPLINE_CURVE_WITH_KNOTS('',1,(#20,#28),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);\n\
         #72=SURFACE_OF_LINEAR_EXTRUSION('',#800,#66);",
    )
}

#[test]
fn swept_plates_contribute_to_the_assembly_bom_and_report() {
    let tmp = TempDirGuard::new("swept-plates");
    let input = tmp.path("plates.step");
    fs::write(&input, swept_plates()).unwrap();
    for command in ["doc.import_assembly", "doc.import_subassembly"] {
        let out = run_plan(
            &tmp.path(""),
            json!([
                {"id":command,"params":{"path":input}},
                {"id":"observe.bom","params":{}},
                {"id":"observe.report","params":{}}
            ]),
        );
        let steps = &out["steps"];
        let row = &steps[1]["result"][0];
        assert_eq!(row["quantity"], 2);
        for result in [&steps[0]["result"], row, &steps[2]["result"]] {
            assert!(
                (result["volume"].as_f64().unwrap() - 4000.).abs() < 1e-8,
                "{result}"
            );
        }
        assert!((steps[2]["result"]["area"].as_f64().unwrap() - 2000.).abs() < 1e-8);
    }
}

#[test]
fn unsupported_sweep_preserves_instances_and_never_reports_partial_mass() {
    let tmp = TempDirGuard::new("step-mass");
    let input = tmp.path("sweep.step");
    // Move one end of the generator off the plane of the actual trims.
    let text = swept_plates().replace("(#20,#28),.UNSPECIFIED.", "(#20,#60),.UNSPECIFIED.");
    fs::write(&input, text).unwrap();
    for command in ["doc.import_assembly", "doc.import_subassembly"] {
        let out = run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.create_body","params":{"width":10,"height":5,"below":1,"above":1}},
                {"id":"doc.occurrence","params":{"definition":"f1"}},
                {"id":command,"params":{"path":input}},
                {"id":"observe.bom","params":{}},
                {"id":"observe.report","params":{}}
            ]),
        );
        let steps = &out["steps"];
        let imported = &steps[2]["result"];
        assert_eq!(imported.get("volume"), Some(&Value::Null));
        assert_eq!(imported["mass_unavailable"].as_object().unwrap().len(), 2);
        let rows = steps[3]["result"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        let volume = rows[0]["volume"].as_f64().expect("measured volume");
        assert!((volume - 100.0).abs() <= 100.0 * f64::EPSILON, "{volume}");
        assert_eq!(rows[1]["quantity"], 2);
        assert!(
            rows[1]["mass_unavailable"]
                .as_str()
                .unwrap()
                .contains("swept face")
        );
        for key in ["volume", "area"] {
            assert_eq!(rows[1].get(key), Some(&Value::Null));
            assert_eq!(steps[4]["result"].get(key), Some(&Value::Null));
        }
    }
    let single = tmp.path("sweep-part.step");
    let assembly = cadio_exchange::read_assembly(&input).unwrap();
    cadio_exchange::write_step(&single, &assembly.instances[0].body, assembly.unit).unwrap();
    let out = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_step","params":{"path":single}}
        ]),
    );
    let part = &out["steps"][0]["result"];
    assert!(part["volume"].is_null() && part["area"].is_null());
    assert!(
        part["mass_unavailable"]
            .as_str()
            .unwrap()
            .contains("swept face")
    );
}

#[test]
fn a_sweep_keeps_repeated_bends_through_reopen_and_step() {
    let tmp = TempDirGuard::new("sweep-bends");
    let doc = tmp.path("bends.cadio");
    let live = tmp.path("live.step");
    let reopened = tmp.path("reopened.step");
    // Each cubic starts and ends at the same height with the same tangent.
    let mut control = vec![[0., 0., 0.]];
    let mut knots = vec![0.; 4];
    for i in 0..12 {
        let x = 18. * f64::from(i);
        control.extend([[x + 6., 3., 0.], [x + 12., -3., 0.], [x + 18., 0., 0.]]);
        knots.extend([f64::from(i + 1); 3]);
    }
    knots.push(12.);
    let weights = vec![1.; control.len()];
    let first = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_profile","params":{"points":[[-1,-1],[1,-1],[1,1],[-1,1]],
                "below":0.5,"above":0.5,"plane":"xy","at":0}},
            {"id":"doc.sweep","params":{"profile":"f1","spine":{
                "kind":"nurbs","degree":3,"control":control,"weights":weights,"knots":knots}}},
            {"id":"observe.report","params":{}},
            {"id":"doc.save","params":{"path":doc}},
            {"id":"doc.export_step","params":{"path":live}}
        ]),
    );
    let second = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":doc}},
            {"id":"observe.report","params":{}},
            {"id":"doc.export_step","params":{"path":reopened}}
        ]),
    );
    // Integrate the speed (18, 9 - 54t(1-t), 0) of one bend independently.
    let length = (0..10000)
        .map(|i| {
            let t = (f64::from(i) + 0.5) / 10000.;
            18_f64.hypot(9. - 54. * t * (1. - t))
        })
        .sum::<f64>()
        / 10000.;
    let expected = 4. * 12. * length;
    let check = |volume: f64| {
        assert!(
            (volume - expected).abs() < 1e-4 * expected,
            "{volume} vs {expected}"
        )
    };
    for report in [&first["steps"][2]["result"], &second["steps"][1]["result"]] {
        assert_eq!(report["bodies"], 1);
        check(report["volume"].as_f64().unwrap());
    }
    assert_eq!(fs::read(&live).unwrap(), fs::read(&reopened).unwrap());
    if let Some(solids) = super::measure_solids(&reopened) {
        assert_eq!(solids.len(), 1);
        check(solids[0][12]);
    }
}
