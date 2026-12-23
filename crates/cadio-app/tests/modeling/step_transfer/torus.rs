use super::super::support::TempDirGuard;
use super::{check_transfer, run_plan};
use serde_json::json;
use std::f64::consts::PI;

#[test]
fn a_complete_ring_survives_step_transfer_and_reexport() {
    let tmp = TempDirGuard::new("complete-ring");
    let original = tmp.path("ring.step");
    let again = tmp.path("again.step");
    let (major, minor) = (31.8, 1.5);
    let volume = 2. * PI * PI * major * minor * minor;
    let area = 4. * PI * PI * major * minor;
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.torus","params":{"major_radius":major,"minor_radius":minor}},
            {"id":"doc.export_step","params":{"path":original}}
        ]),
    );
    let result = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_step","params":{"path":original}},
            {"id":"observe.report","params":{}},
            {"id":"doc.export_step","params":{"path":again}}
        ]),
    );
    let report = &result["steps"][1]["result"];
    assert!((report["area"].as_f64().unwrap() - area).abs() < 1e-7);
    assert!((report["volume"].as_f64().unwrap() - volume).abs() < 1e-7);
    for path in [original, again] {
        check_transfer(&path, &["1", &volume.to_string(), "0", "0", "0"]);
    }
}

#[test]
fn a_reopened_assembly_transfers_both_turned_rings() {
    let tmp = TempDirGuard::new("placed-rings");
    let doc = tmp.path("rings.cadio");
    let step = tmp.path("rings.step");
    let source = r#"use cadio_design::{Part,Assembly,Placement,mm};
pub fn seal()->Part { Part::new("seal").torus("ring",12.5,2.75) }
pub fn product()->Result<Assembly,String> {
    let mut a=Assembly::new("product");
    a=a.place("seal",Placement::at(mm(12.0),mm(-25.0),mm(9.0)).tilted(34.0).turned(27.0),1)?;
    a=a.place("seal",Placement::at(mm(-50.0),mm(5.0),mm(7.0)).rolled(90.0),1)?;
    Ok(a)
}"#;
    let result = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.apply_rust_dsl","params":{"source":source}},
            {"id":"doc.save","params":{"path":doc}},
            {"id":"doc.open","params":{"path":doc}},
            {"id":"doc.export_step","params":{"path":step}}
        ]),
    );
    let export = &result["steps"][3]["result"];
    assert_eq!(export["definitions"], 1);
    assert_eq!(export["instances"], 2);
    let volume = 2. * 2. * PI * PI * 12.5 * 2.75 * 2.75;
    check_transfer(
        &step,
        &["2", &volume.to_string(), "12", "-25", "9", "-50", "5", "7"],
    );
}

#[test]
fn a_shaft_intersection_keeps_the_inside_band_across_the_seam() {
    use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};

    let tmp = TempDirGuard::new("inside-band");
    let step = tmp.path("common.step");
    let document = tmp.path("common.cadio");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.torus","params":{"major_radius":6,"minor_radius":2}},
            {"id":"doc.create_cylinder","params":{"radius":6,"height":8}},
            {"id":"doc.place","params":{"id":"f2","x":0}},
            {"id":"doc.combine","params":{"a":"f1","b":"f2","operation":"intersection"}},
            {"id":"doc.save","params":{"path":document}},
            {"id":"doc.open","params":{"path":document}},
            {"id":"doc.export_step","params":{"path":step}}
        ]),
    );
    // The inner half of a radius-2 disk revolved around the shaft axis.
    let expected = 24. * PI * PI - 32. * PI / 3.;
    if let Some(solids) = super::measure_solids(&step) {
        assert_eq!(solids.len(), 1);
        assert!((solids[0][12] - expected).abs() < 2e-5);
    }
    let (body, _) = cadio_exchange::read_step(&step).unwrap();
    cadio_kernel::validate::validate(&body).unwrap();
    let mesh = tessellate(&body, body.tolerance).unwrap();
    assert!(is_closed(&mesh));
    assert!((mesh_volume(&mesh) / expected - 1.).abs() < 0.001);
}

#[test]
fn hollow_torus_and_hollow_swept_pipe_replay_cleanly_across_save_and_open() {
    let tmp = TempDirGuard::new("hollow-replay");
    let doc = tmp.path("hollow.cadio");
    let source = r#"use cadio_design::{Part, Profile, SweepCurve, UnitExt};
pub fn manifold() -> Part {
    Part::new("manifold")
        .sweep(
            "pipe",
            Profile::annulus(4.0.mm(), 3.0.mm()),
            SweepCurve::Circle {
                centre: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                radius: 20.0,
                start: 0.0,
                span: 1.5707963267948966,
            },
        )
        .torus_tube("collector", 40.0.mm(), 7.0.mm(), 5.5.mm())
}"#;
    let result = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.apply_rust_dsl","params":{"source":source}},
            {"id":"doc.save","params":{"path":doc}},
            {"id":"doc.open","params":{"path":doc}},
            {"id":"observe.report","params":{}}
        ]),
    );
    let report = &result["steps"][3]["result"];
    let expected_pipe = 20.0 * std::f64::consts::FRAC_PI_2 * PI * (16.0 - 9.0);
    let expected_collector = 2.0 * PI * PI * 40.0 * (49.0 - 30.25);
    let expected_total = expected_pipe + expected_collector;
    let actual = report["volume"].as_f64().expect("reported total volume");
    assert!(
        (actual - expected_total).abs() / expected_total < 2e-2,
        "replayed hollow total volume {actual} vs {expected_total}"
    );

    // Verify STEP export + reimport round-trip preserves the BREP_WITH_VOIDS hollow torus
    // and hollow swept tube volumes.
    let step = tmp.path("hollow.step");
    let step_result = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":doc}},
            {"id":"doc.export_step","params":{"path":step}},
            {"id":"doc.new","params":{}},
            {"id":"doc.import_assembly","params":{"path":step}},
            {"id":"observe.report","params":{}}
        ]),
    );
    let step_vol = step_result["steps"][4]["result"]["volume"]
        .as_f64()
        .expect("reimported STEP hollow total volume");
    assert!(
        (step_vol - expected_total).abs() / expected_total < 2e-2,
        "STEP round-trip hollow total volume {step_vol} vs {expected_total}"
    );
}

#[test]
fn hollow_sweep_rejects_offset_circular_profile() {
    let start = cadio_model::Point2::new(9.0, 0.0);
    let offset_circle = cadio_model::Profile::from_segments(vec![cadio_model::Segment::Arc {
        centre: cadio_model::Point2::new(5.0, 0.0),
        radius: 4.0,
        from: start,
        to: start,
        turn: cadio_model::Turn::Ccw,
    }]);
    assert!(
        cadio_kernel::loft::circular_profile_radius(&offset_circle).is_none(),
        "non-origin-centered circular profile must be rejected by circular_profile_radius"
    );
}

#[test]
fn closed_spine_hollow_sweep_exports_step_with_void_boundary() {
    let spine = cadio_model::CurveDef::circle(
        cadio_model::Point3::new(0.0, 0.0, 0.0),
        cadio_model::Vector3::new(0.0, 0.0, 1.0),
        30.0,
    );
    let body = cadio_kernel::loft::sweep_hollow_tube(
        5.0,
        3.5,
        &spine,
        cadio_kernel::loft::SweepOptions::default(),
        cadio_model::Tolerance::default(),
    )
    .expect("closed hollow sweep");
    assert_eq!(body.shells.len(), 2);
    assert!(matches!(
        body.shells[0].boundary,
        Some(cadio_model::SolidBoundary::Outer(_))
    ));
    assert!(matches!(
        body.shells[1].boundary,
        Some(cadio_model::SolidBoundary::Void(_))
    ));
    let step_path = std::env::temp_dir().join(format!(
        "cadio-closed-hollow-sweep-{}.step",
        std::process::id()
    ));
    cadio_exchange::write_step(&step_path, &body, cadio_model::Unit::Millimetre)
        .expect("STEP export of closed hollow sweep");
    let step = std::fs::read_to_string(&step_path).expect("read exported STEP");
    let _ = std::fs::remove_file(&step_path);
    assert!(
        step.contains("BREP_WITH_VOIDS"),
        "expected BREP_WITH_VOIDS in exported STEP"
    );
}
