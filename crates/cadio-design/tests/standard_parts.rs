//! Integration tests for `cadio_design::standard` built-in standard parts and `eval_rust_dsl` wiring.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use std::f64::consts::PI;

use cadio_design::standard::{
    BearingSeries, ExtrusionSeries, FastenerStandard, IsoMetricSize, ThreadMode, bearing,
    custom_bearing, custom_t_slot_extrusion, external_thread, helical_gear, hex_bolt,
    hex_bolt_custom, hex_nut, socket_head_cap_screw, spur_gear, t_slot_extrusion, washer,
};
use cadio_design::{Placement, eval_rust_dsl, stdlib};
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{Body, Tolerance, Unit};

fn body_bounds(body: &Body) -> ([f64; 3], [f64; 3]) {
    let mesh = tessellate(body, body.tolerance).expect("tessellate");
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for tri in &mesh {
        for p in [tri.a, tri.b, tri.c] {
            lo[0] = lo[0].min(p.x);
            lo[1] = lo[1].min(p.y);
            lo[2] = lo[2].min(p.z);
            hi[0] = hi[0].max(p.x);
            hi[1] = hi[1].max(p.y);
            hi[2] = hi[2].max(p.z);
        }
    }
    (lo, hi)
}

fn body_fingerprint(body: &Body) -> (Vec<u64>, Vec<u64>, Vec<u64>) {
    (
        body.vertices.iter().map(|v| v.id.value()).collect(),
        body.edges.iter().map(|e| e.id.value()).collect(),
        body.shells
            .iter()
            .flat_map(|s| s.faces.iter().map(|f| f.id.value()))
            .collect(),
    )
}

#[test]
fn iso_m8_hex_bolt_true_helical_cosmetic_and_hex_nut_build_deterministically() {
    // ISO 4017 M8 x 25 mm hex bolt with TrueHelical thread and 0.5-turn lead-in.
    let bolt_builder = hex_bolt("m8_bolt", IsoMetricSize::M8, 25.0)
        .standard(FastenerStandard::Iso4017)
        .thread_mode(ThreadMode::TrueHelical)
        .lead_in_turns(0.5)
        .lead_out_turns(0.5);

    let bolt_meta = bolt_builder
        .thread_metadata()
        .expect("bolt thread metadata");
    assert_eq!(bolt_meta.designation, "M8x1.25");
    assert!((bolt_meta.pitch_mm - 1.25).abs() < 1e-12);
    let expected_minor = 8.0 - 2.0 * (5.0 / 8.0) * (3.0_f64.sqrt() / 2.0 * 1.25);
    assert!((bolt_meta.minor_diameter_mm - expected_minor).abs() < 1e-12);

    // Verify direct exact kernel helical B-Rep build wiring (`cadio_kernel::thread`) for M8x1.25.
    let kernel_shank = external_thread("m8_kernel_shank", 8.0, 1.25, 3.75)
        .lead_in_turns(0.5)
        .lead_out_turns(0.5)
        .build_body(Tolerance::default())
        .expect("kernel helical shank");
    validate(&kernel_shank).expect("kernel helical shank validates");
    assert!(is_closed(
        &tessellate(&kernel_shank, kernel_shank.tolerance).unwrap()
    ));

    let bolt_part = bolt_builder.clone().build().expect("lower M8 bolt");
    let bolt_prog = bolt_part.program(Unit::Millimetre);
    assert!(!bolt_prog.program.is_empty());
    let bolt_body = bolt_part.body().expect("build M8 bolt body");
    validate(&bolt_body).expect("M8 bolt validates");
    assert!(is_closed(
        &tessellate(&bolt_body, bolt_body.tolerance).unwrap()
    ));

    // Across-flats of M8 ISO 4017 hex head is 13.0 mm (flat-to-flat Y span = 13.0 mm, corner-to-corner X = 13 / (sqrt(3)/2)).
    let (bolt_lo, bolt_hi) = body_bounds(&bolt_body);
    let bolt_af = bolt_hi[1] - bolt_lo[1];
    assert!(
        (bolt_af - 13.0).abs() <= 1e-3,
        "M8 ISO 4017 across flats {bolt_af} vs 13.0 mm"
    );
    assert!(
        (bolt_hi[2] - 5.3).abs() <= 1e-3,
        "M8 ISO 4017 head height {} vs 5.3 mm",
        bolt_hi[2]
    );
    assert!(
        (bolt_lo[2] - (-25.0)).abs() <= 1e-3,
        "M8 bolt shank bottom {} vs -25.0 mm",
        bolt_lo[2]
    );

    // Repeat build yields byte-identical topology and EntityId sequence.
    let bolt_body_b = bolt_builder.build().unwrap().body().unwrap();
    assert_eq!(body_fingerprint(&bolt_body), body_fingerprint(&bolt_body_b));

    // Switching to ThreadMode::Cosmetic yields a lighter schematic shank carrying M8x1.25 metadata.
    let cosmetic_part = hex_bolt("m8_bolt_cosmetic", IsoMetricSize::M8, 25.0)
        .thread_mode(ThreadMode::Cosmetic)
        .build()
        .expect("cosmetic M8 bolt");
    let cosmetic_body = cosmetic_part.body().expect("cosmetic bolt body");
    validate(&cosmetic_body).expect("cosmetic bolt validates");
    assert!(
        cosmetic_body.face_count() < bolt_body.face_count(),
        "cosmetic bolt ({} faces) must be lighter than true helical ({} faces)",
        cosmetic_body.face_count(),
        bolt_body.face_count()
    );
    let thread_cf = cosmetic_part
        .custom_features()
        .iter()
        .find(|cf| cf.type_id == "cadio.standard.cosmetic_thread")
        .expect("cosmetic thread metadata present");
    assert_eq!(thread_cf.display_name, "M8x1.25");
    assert_eq!(thread_cf.params["pitch_mm"], serde_json::json!(1.25));

    // ISO 4032 M8 hex nut: across_flats = 13.0 mm, height = 6.8 mm, minor-diameter bore.
    let nut_part = hex_nut("m8_nut", IsoMetricSize::M8)
        .build()
        .expect("M8 ISO 4032 hex nut");
    let nut_body = nut_part.body().expect("M8 nut body");
    validate(&nut_body).expect("M8 nut validates");
    assert!(is_closed(
        &tessellate(&nut_body, nut_body.tolerance).unwrap()
    ));

    let (nut_lo, nut_hi) = body_bounds(&nut_body);
    assert!((nut_hi[1] - nut_lo[1] - 13.0).abs() <= 1e-3);
    assert!((nut_hi[2] - nut_lo[2] - 6.8).abs() <= 1e-3);

    // Exact volume check for hex nut: (sqrt(3)/2 * s^2 - pi * r1^2) * h.
    let hex_area = 0.5 * 3.0_f64.sqrt() * 13.0 * 13.0;
    let bore_area = PI * (expected_minor * 0.5).powi(2);
    let expected_nut_vol = (hex_area - bore_area) * 6.8;
    let measured_nut_vol = mass::volume(&nut_body);
    assert!(
        (measured_nut_vol - expected_nut_vol).abs() / expected_nut_vol < 1e-3,
        "M8 nut volume {measured_nut_vol} vs expected {expected_nut_vol}"
    );

    let nut_body_b = hex_nut("m8_nut", IsoMetricSize::M8)
        .build()
        .unwrap()
        .body()
        .unwrap();
    assert_eq!(body_fingerprint(&nut_body), body_fingerprint(&nut_body_b));
}

#[test]
fn iso_4014_shcs_and_iso_7089_washer_build_and_validate() {
    let partial_bolt = hex_bolt("m10_iso4014", IsoMetricSize::M10, 50.0)
        .standard(FastenerStandard::Iso4014)
        .thread_mode(ThreadMode::Cosmetic)
        .build()
        .expect("ISO 4014 M10x50 bolt");
    validate(&partial_bolt.body().expect("ISO 4014 body")).expect("ISO 4014 valid");

    let shcs = socket_head_cap_screw("m6_shcs", IsoMetricSize::M6, 20.0)
        .thread_mode(ThreadMode::Cosmetic)
        .build()
        .expect("ISO 4762 M6 SHCS");
    validate(&shcs.body().expect("SHCS body")).expect("SHCS valid");

    let w = washer("m8_washer", IsoMetricSize::M8)
        .build()
        .expect("ISO 7089 M8 washer");
    let wb = w.body().expect("washer body");
    validate(&wb).expect("washer valid");
    let expected_w_vol = PI * (8.0_f64.powi(2) - 4.2_f64.powi(2)) * 1.6;
    assert!((mass::volume(&wb) - expected_w_vol).abs() < 1e-3);

    // Every ISO metric table size M2..M24 has consistent monotonic dimensions.
    for size in IsoMetricSize::ALL {
        let d = size.dimensions();
        assert!(d.nominal_diameter_mm > 0.0);
        assert!(d.coarse_pitch_mm > d.fine_pitch_mm);
        assert!(d.hex_across_flats_mm > d.nominal_diameter_mm);
        assert!(d.washer_outer_dia_mm > d.washer_inner_dia_mm);
    }
}

#[test]
fn standard_spur_and_helical_gears_match_closed_form_dimensions_and_validate() {
    let spur_builder = spur_gear("spur_m2_z20", 2.0, 20, 10.0)
        .pressure_angle_deg(20.0)
        .backlash_mm(0.1)
        .root_fillet_mm(0.4)
        .bore_diameter_mm(10.0)
        .keyway(3.0, 1.4);
    let g_spur = spur_builder.geometry().expect("spur geometry");
    assert!((g_spur.pitch_diameter_mm() - 40.0).abs() < 1e-12);
    assert!((g_spur.base_diameter_mm() - 40.0 * 20.0_f64.to_radians().cos()).abs() < 1e-12);
    assert!((g_spur.pitch_tooth_thickness_mm - (PI * 2.0 / 2.0 - 0.1)).abs() < 1e-12);

    let spur_part = spur_builder.clone().build().expect("spur gear part");
    let spur_body = spur_part.body().expect("spur gear body");
    validate(&spur_body).expect("spur gear part validates");
    assert!(is_closed(
        &tessellate(&spur_body, spur_body.tolerance).unwrap()
    ));

    let expected_vol = g_spur.exact_volume_mm3().expect("exact gear volume");
    let measured_spur_vol = mass::volume(&spur_body);
    assert!(
        (measured_spur_vol - expected_vol).abs() / expected_vol < 5e-3,
        "spur gear part volume {measured_spur_vol} vs exact {expected_vol}"
    );

    let helical_builder = helical_gear("helical_m2_z20", 2.0, 20, 10.0, 15.0)
        .pressure_angle_deg(20.0)
        .backlash_mm(0.1)
        .root_fillet_mm(0.4)
        .bore_diameter_mm(10.0)
        .keyway(3.0, 1.4);
    let helical_part = helical_builder.clone().build().expect("helical gear part");
    let helical_body = helical_part.body().expect("helical gear body");
    validate(&helical_body).expect("helical gear part validates");
    assert!(is_closed(
        &tessellate(&helical_body, helical_body.tolerance).unwrap()
    ));

    let measured_helical_vol = mass::volume(&helical_body);
    assert!(
        (measured_helical_vol - expected_vol).abs() / expected_vol < 1e-2,
        "helical gear part volume {measured_helical_vol} vs exact {expected_vol}"
    );
}

#[test]
fn bearings_and_tslot_extrusions_evaluate_in_eval_rust_dsl_deterministically() {
    let source = r#"
use cadio_design::{Part, Placement};
use cadio_design::standard::{BearingSeries, ExtrusionSeries};

pub fn bearing_608() -> Part {
    standard::bearing("b608", BearingSeries::B608, Placement::origin()).unwrap()
}

pub fn rail_2020() -> Part {
    standard::t_slot_extrusion("rail2020", ExtrusionSeries::S2020, 200.0, Placement::origin()).unwrap()
}

pub fn gear_m2() -> Part {
    standard::spur_gear("g20", 2.0, 20, 10.0)
        .pressure_angle_deg(20.0)
        .backlash_mm(0.1)
        .bore_diameter_mm(10.0)
        .keyway(3.0, 1.4)
        .build()
        .unwrap()
}
"#;
    let eval_a = eval_rust_dsl(source).expect("eval standard parts DSL");
    let eval_b = eval_rust_dsl(source).expect("repeat eval standard parts DSL");
    assert_eq!(
        eval_a.document, eval_b.document,
        "deterministic document lowering"
    );
    assert_eq!(eval_a.parts.len(), 3);

    // Verify 608 bearing envelope: 8 x 22 x 7 mm.
    let b608 = eval_a.parts[0].body().expect("608 body");
    validate(&b608).expect("608 valid");
    assert!(is_closed(&tessellate(&b608, b608.tolerance).unwrap()));
    let (lo, hi) = body_bounds(&b608);
    assert!(((hi[0] - lo[0]) - 22.0).abs() <= 1e-2);
    assert!(((hi[1] - lo[1]) - 22.0).abs() <= 1e-2);
    assert!(((hi[2] - lo[2]) - 7.0).abs() <= 1e-3);

    // Verify 2020 T-slot extrusion envelope: 20 x 20 x 200 mm.
    let rail = eval_a.parts[1].body().expect("2020 rail body");
    validate(&rail).expect("2020 rail valid");
    assert!(is_closed(&tessellate(&rail, rail.tolerance).unwrap()));
    let (rlo, rhi) = body_bounds(&rail);
    assert!(((rhi[0] - rlo[0]) - 20.0).abs() <= 1e-3);
    assert!(((rhi[1] - rlo[1]) - 20.0).abs() <= 1e-3);
    assert!(((rhi[2] - rlo[2]) - 200.0).abs() <= 1e-3);

    // Verify all ISO 15 bearing series and extrusion series build cleanly.
    for series in [
        BearingSeries::B608,
        BearingSeries::B6000,
        BearingSeries::B6204,
        BearingSeries::B6208,
    ] {
        let p = bearing("b", series, Placement::origin()).expect("bearing series");
        validate(&p.body().expect("bearing body")).expect("bearing valid");
    }
    for series in ExtrusionSeries::ALL {
        let p =
            t_slot_extrusion("ext", series, 50.0, Placement::origin()).expect("extrusion series");
        validate(&p.body().expect("extrusion body")).expect("extrusion valid");
    }

    // Legacy `cadio_design::stdlib` entry points stay 100% compatible.
    validate(
        &stdlib::hex_bolt("old_bolt", 6.0, 16.0, 4.0, Placement::origin())
            .unwrap()
            .body()
            .unwrap(),
    )
    .unwrap();
    validate(
        &stdlib::washer("old_washer", 6.4, 12.0, 1.6, Placement::origin())
            .unwrap()
            .body()
            .unwrap(),
    )
    .unwrap();
    validate(
        &stdlib::ball_bearing("old_bearing", 8.0, 22.0, 7.0, Placement::origin())
            .unwrap()
            .body()
            .unwrap(),
    )
    .unwrap();
    validate(
        &stdlib::t_slot_extrusion("old_rail", 20.0, 60.0, Placement::origin())
            .unwrap()
            .body()
            .unwrap(),
    )
    .unwrap();
}

#[test]
fn invalid_standard_part_dimensions_refuse_upfront_with_typed_diagnostics() {
    // Fastener with pitch <= 0 or pitch >= 0.5 * nominal_diameter_mm
    let err = hex_bolt("bad_p0", IsoMetricSize::M8, 20.0)
        .pitch_mm(0.0)
        .build()
        .expect_err("pitch <= 0 must refuse");
    assert_eq!(err.component, "hex_bolt");
    assert_eq!(err.parameter, "pitch_mm");

    let err = hex_bolt("bad_pbig", IsoMetricSize::M8, 20.0)
        .pitch_mm(4.0) // == 0.5 * 8.0
        .build()
        .expect_err("pitch >= 0.5 * d must refuse");
    assert_eq!(err.component, "hex_bolt");
    assert_eq!(err.parameter, "pitch_mm");

    let err = external_thread("bad_t", 8.0, 4.5, 20.0)
        .build()
        .expect_err("thread pitch >= 0.5 * d must refuse");
    assert_eq!(err.component, "external_thread");
    assert_eq!(err.parameter, "pitch_mm");

    let err = hex_bolt_custom("bad_af", 8.0, 1.25, 20.0, 7.0, 5.0)
        .build()
        .expect_err("af <= d must refuse");
    assert_eq!(err.parameter, "across_flats_mm");

    // Gear with z < 5, module <= 0, or bore + keyway cutting through root diameter
    let err = spur_gear("bad_z", 2.0, 4, 10.0)
        .build()
        .expect_err("z < 5 must refuse");
    assert_eq!(err.component, "spur_gear");
    assert_eq!(err.parameter, "teeth");

    let err = spur_gear("bad_m", 0.0, 20, 10.0)
        .build()
        .expect_err("module <= 0 must refuse");
    assert_eq!(err.component, "spur_gear");
    assert_eq!(err.parameter, "module_mm");

    let err = spur_gear("bad_kw", 2.0, 20, 10.0)
        .bore_diameter_mm(32.0)
        .keyway(6.0, 2.5)
        .build()
        .expect_err("bore + keyway cutting root must refuse");
    assert_eq!(err.component, "spur_gear");
    assert_eq!(err.parameter, "keyway");

    // Bearing with outer_dia_mm <= bore_dia_mm
    let err = custom_bearing("bad_b", 20.0, 20.0, 7.0, Placement::origin())
        .expect_err("outer <= bore must refuse");
    assert_eq!(err.component, "bearing");
    assert_eq!(err.parameter, "outer_dia_mm");

    // Extrusion with non-positive size or length
    let err = custom_t_slot_extrusion("bad_s", 0.0, 100.0, Placement::origin())
        .expect_err("non-positive size must refuse");
    assert_eq!(err.component, "t_slot_extrusion");
    assert_eq!(err.parameter, "profile_size_mm");

    let err = t_slot_extrusion("bad_l", ExtrusionSeries::S2020, -10.0, Placement::origin())
        .expect_err("non-positive length must refuse");
    assert_eq!(err.component, "t_slot_extrusion");
    assert_eq!(err.parameter, "length_mm");

    // DSL refusal propagates typed component & parameter message cleanly without partial document.
    let bad_dsl = r#"
use cadio_design::Part;
pub fn bad() -> Part {
    standard::spur_gear("g", 2.0, 3, 10.0).build().unwrap()
}
"#;
    let dsl_err = eval_rust_dsl(bad_dsl).expect_err("invalid gear DSL must refuse");
    assert!(
        dsl_err.message.contains("spur_gear") && dsl_err.message.contains("teeth"),
        "unexpected DSL error: {dsl_err}"
    );
}
