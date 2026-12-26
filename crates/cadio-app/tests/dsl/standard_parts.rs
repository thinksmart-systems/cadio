//! End-to-end DSL workbench tests for `cadio_design::standard` built-in standard parts
//! (ISO fasteners, helical threads, involute spur & helical gears, ISO 15 bearings, T-slot extrusions).

use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use serde_json::json;

#[test]
fn standard_parts_dsl_evaluates_live_in_workbench_without_plugin_host() {
    let mut app = super::mounted();

    let source = r#"
use cadio_design::{Part, Placement};
use cadio_design::standard::{BearingSeries, ExtrusionSeries, IsoMetricSize, ThreadMode};

pub fn bearing_608() -> Part {
    standard::bearing("b608", BearingSeries::B608, Placement::origin()).unwrap()
}

pub fn rail_2020() -> Part {
    standard::t_slot_extrusion("rail_2020", ExtrusionSeries::S2020, 200.0, Placement::origin()).unwrap()
}

pub fn m8_bolt() -> Part {
    standard::hex_bolt("m8_bolt", IsoMetricSize::M8, 25.0)
        .thread_mode(ThreadMode::Cosmetic)
        .build()
        .unwrap()
}

pub fn m8_nut() -> Part {
    standard::hex_nut("m8_nut", IsoMetricSize::M8)
        .build()
        .unwrap()
}

pub fn spur_m2_z20() -> Part {
    standard::spur_gear("spur_m2_z20", 2.0, 20, 10.0)
        .pressure_angle_deg(20.0)
        .backlash_mm(0.1)
        .root_fillet_mm(0.4)
        .bore_diameter_mm(10.0)
        .keyway(3.0, 1.4)
        .build()
        .unwrap()
}

pub fn helical_m2_z20() -> Part {
    standard::helical_gear("helical_m2_z20", 2.0, 20, 10.0, 15.0)
        .pressure_angle_deg(20.0)
        .backlash_mm(0.1)
        .root_fillet_mm(0.4)
        .bore_diameter_mm(10.0)
        .keyway(3.0, 1.4)
        .build()
        .unwrap()
}
"#;

    let applied = app
        .call("doc.apply_rust_dsl", json!({ "source": source }))
        .expect("apply_rust_dsl with standard parts");
    assert!(
        applied["records"].as_u64().unwrap() >= 6,
        "expected lowered standard-part records: {applied}"
    );

    let report = app.call("observe.report", json!({})).expect("report");
    assert!(
        report["bodies"].as_u64().unwrap() >= 6,
        "expected >= 6 evaluated bodies: {report}"
    );

    let shell = app.state.borrow();
    let features = shell.session().features();
    for expected_prefix in [
        "b608/",
        "rail_2020/",
        "m8_bolt/",
        "m8_nut/",
        "spur_m2_z20/",
        "helical_m2_z20/",
    ] {
        let feat = features
            .iter()
            .rev()
            .find(|f| f.id.starts_with(expected_prefix) && f.body.is_some())
            .unwrap_or_else(|| panic!("missing evaluated body for `{expected_prefix}`"));
        let body = feat.body.as_ref().expect("body");
        validate(body).unwrap_or_else(|e| panic!("`{}` failed validate: {e:?}", feat.id));
        let mesh = tessellate(body, body.tolerance).expect("tessellate");
        assert!(is_closed(&mesh), "`{}` mesh must be closed", feat.id);
        assert!(
            mass::volume(body) > 0.0,
            "`{}` must have positive volume",
            feat.id
        );
    }
}

#[test]
fn invalid_standard_parts_dsl_refuses_cleanly_in_workbench() {
    let mut app = super::mounted();
    let bad_source = r#"
use cadio_design::{Part, Placement};
pub fn bad_bearing() -> Part {
    standard::custom_bearing("b", 12.0, 10.0, 7.0, Placement::origin()).unwrap()
}
"#;
    let err = app
        .call("doc.apply_rust_dsl", json!({ "source": bad_source }))
        .expect_err("invalid bearing must be refused");
    let msg = err.to_string();
    assert!(
        msg.contains("bearing") && msg.contains("outer_dia_mm"),
        "expected component + parameter in refusal, got: {msg}"
    );
}
