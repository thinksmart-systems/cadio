//! Behavior-driven tests for the 6 standard structural profiles in `cadio-design`
//! (both fluent Rust API and `eval_rust_dsl`) plus STEP round-trip of a coped weldment tube.

#![allow(clippy::expect_used)]

use std::collections::BTreeMap;
use std::f64::consts::PI;

use cadio_design::prelude::*;
use cadio_design::{eval_rust_dsl, eval_rust_dsl_with_overrides};
use cadio_exchange::step::{read_step, write_step};
use cadio_kernel::mass::try_volume;
use cadio_kernel::validate::validate;
use cadio_kernel::weldment::cope_member_to_body;
use cadio_model::{Point3, Tolerance, Unit};

#[test]
fn all_six_structural_profiles_evaluate_via_rust_api_with_exact_areas() {
    let length = 100.0;
    let path = [[0.0, 0.0, 0.0], [0.0, 0.0, length]];

    // 1. Square tube (40x40, wall 4, sharp corners r=0)
    let sq = Profile::square_tube(40.0, 4.0, 0.0);
    let expected_sq_area = 40.0 * 40.0 - 32.0 * 32.0; // 576 mm^2
    assert!((sq.area() - expected_sq_area).abs() < 1e-6);

    // 2. Rect tube (60x40, wall 3, corner radius 6)
    let rect = Profile::rect_tube(60.0, 40.0, 3.0, 6.0);
    // Outer area = 60*40 - (4 - pi)*6^2; inner hole uses 8-seg corner approximation at r_i = 3.
    let expected_rect_outer = 60.0 * 40.0 - (4.0 - PI) * 36.0;
    let expected_rect_inner_exact = 54.0 * 34.0 - (4.0 - PI) * 9.0;
    let expected_rect_area = expected_rect_outer - expected_rect_inner_exact;
    assert!(
        (rect.area() - expected_rect_area).abs() < 0.2,
        "rect_tube area={}, expected ~{expected_rect_area}",
        rect.area()
    );

    // 3. Round tube (OD 40, wall 3 -> R=20, r=17)
    let round = Profile::round_tube(40.0, 3.0);
    let expected_round_area = PI * (20.0 * 20.0 - 17.0 * 17.0);
    assert!((round.area() - expected_round_area).abs() < 1e-6);

    // 4. Angle iron (50x50, t=5) -> (50 + 50 - 5) * 5 = 475 mm^2
    let angle = Profile::angle_iron(50.0, 50.0, 5.0);
    assert!((angle.area() - 475.0).abs() < 1e-6);

    // 5. C-channel (80 high, 40 flange, 5 web, 6 flange) -> 2*40*6 + (80-12)*5 = 820 mm^2
    let channel = Profile::c_channel(80.0, 40.0, 5.0, 6.0);
    assert!((channel.area() - 820.0).abs() < 1e-6);

    // 6. I-beam (100 high, 60 flange, 6 web, 8 flange) -> 2*60*8 + (100-16)*6 = 1464 mm^2
    let ibeam = Profile::i_beam(100.0, 60.0, 6.0, 8.0);
    assert!((ibeam.area() - 1464.0).abs() < 1e-6);

    let cases: [(&str, Profile<cadio_design::Closed>, f64); 6] = [
        ("sq_tube", sq, expected_sq_area),
        ("rect_tube", rect, expected_rect_area),
        ("round_tube", round, expected_round_area),
        ("angle_iron", angle, 475.0),
        ("c_channel", channel, 820.0),
        ("i_beam", ibeam, 1464.0),
    ];

    for (name, profile, expected_area) in cases {
        let part = Part::new(name).sweep("beam", profile, path);
        let body = part
            .body_with(None)
            .unwrap_or_else(|e| panic!("Part `{name}` failed to evaluate: {e:?}"))
            .body;
        assert!(validate(&body).is_ok(), "`{name}` body must validate");
        let vol = try_volume(&body).expect("volume");
        let measured_area = vol / length;
        let rel_err = (measured_area - expected_area).abs() / expected_area;
        assert!(
            rel_err < 1e-3,
            "`{name}` cross-section area mismatch: measured={measured_area:.4}, expected={expected_area:.4}"
        );
    }
}

#[test]
fn all_six_structural_profiles_evaluate_via_eval_rust_dsl() {
    let source = r#"
use cadio_design::prelude::*;

pub fn sq() -> Part {
    Part::new("sq").sweep("beam", Profile::square_tube(40.0, 4.0, 0.0), [[0.0, 0.0, 0.0], [0.0, 0.0, 100.0]])
}

pub fn rect() -> Part {
    Part::new("rect").sweep("beam", Profile::rect_tube(60.0, 40.0, 3.0, 4.0), [[0.0, 0.0, 0.0], [0.0, 0.0, 100.0]])
}

pub fn round() -> Part {
    Part::new("round").sweep("beam", Profile::round_tube(40.0, 3.0), [[0.0, 0.0, 0.0], [0.0, 0.0, 100.0]])
}

pub fn angle() -> Part {
    Part::new("angle").sweep("beam", Profile::angle_iron(50.0, 50.0, 5.0), [[0.0, 0.0, 0.0], [0.0, 0.0, 100.0]])
}

pub fn chan() -> Part {
    Part::new("chan").sweep("beam", Profile::c_channel(80.0, 40.0, 5.0, 6.0), [[0.0, 0.0, 0.0], [0.0, 0.0, 100.0]])
}

pub fn ibeam() -> Part {
    Part::new("ibeam").sweep("beam", Profile::i_beam(100.0, 60.0, 6.0, 8.0), [[0.0, 0.0, 0.0], [0.0, 0.0, 100.0]])
}
"#;

    let evaluated = eval_rust_dsl(source).expect("eval_rust_dsl must succeed for all 6 profiles");
    assert_eq!(evaluated.parts.len(), 6);

    let expected_areas = [
        ("sq", 576.0),
        (
            "rect",
            (60.0 * 40.0 - (4.0 - PI) * 16.0) - (54.0 * 34.0 - (4.0 - PI) * 1.0),
        ),
        ("round", PI * (20.0 * 20.0 - 17.0 * 17.0)),
        ("angle", 475.0),
        ("chan", 820.0),
        ("ibeam", 1464.0),
    ];

    for (name, expected_area) in expected_areas {
        let part = evaluated
            .parts
            .iter()
            .find(|p| p.name() == name)
            .unwrap_or_else(|| panic!("missing evaluated part `{name}`"));
        let body = part
            .body_with(None)
            .unwrap_or_else(|e| panic!("DSL part `{name}` failed to evaluate: {e:?}"))
            .body;
        assert!(validate(&body).is_ok());
        let measured_area = try_volume(&body).expect("volume") / 100.0;
        let rel_err = (measured_area - expected_area).abs() / expected_area;
        assert!(
            rel_err < 1e-3,
            "DSL `{name}` area mismatch: measured={measured_area:.4}, expected={expected_area:.4}"
        );
    }
}

#[test]
fn coped_round_tube_survives_step_export_round_trip() {
    let tol = Tolerance::default();
    let primary = Part::new("primary")
        .sweep(
            "pipe",
            Profile::round_tube(40.0, 3.0),
            [[0.0, 0.0, -50.0], [0.0, 0.0, 50.0]],
        )
        .body_with(None)
        .expect("primary pipe")
        .body;
    let raw_branch = Part::new("branch")
        .sweep(
            "pipe",
            Profile::round_tube(24.0, 2.0),
            [[0.0, 0.0, 0.0], [80.0, 0.0, 0.0]],
        )
        .body_with(None)
        .expect("branch pipe")
        .body;

    let coped = cope_member_to_body(&raw_branch, &primary, Point3::new(70.0, 11.0, 0.0), tol)
        .expect("saddle cope");
    assert!(validate(&coped).is_ok());

    let step_path = std::env::temp_dir().join(format!(
        "cadio-weldment-coped-roundtrip-{}.step",
        std::process::id()
    ));
    write_step(&step_path, &coped, Unit::Millimetre).expect("STEP export must succeed");
    let step_text = std::fs::read_to_string(&step_path).expect("read STEP file");
    assert!(step_text.contains("ISO-10303-21;"));
    let (imported, _unit) = read_step(&step_path).expect("STEP import round-trip must succeed");
    let _ = std::fs::remove_file(&step_path);
    assert!(
        !imported.shells.is_empty(),
        "STEP round-trip must yield a body"
    );
    let orig_vol = try_volume(&coped).expect("orig vol");
    let imp_vol = try_volume(&imported).expect("imported vol");
    let rel_diff = (orig_vol - imp_vol).abs() / orig_vol;
    assert!(
        rel_diff < 1e-2,
        "STEP round-trip volume mismatch: orig={orig_vol:.2}, imported={imp_vol:.2}"
    );
}

#[test]
fn structural_profile_param_bindings_update_lowered_document_and_geometry() {
    let source = r#"
use cadio_design::prelude::*;

#[param]
const TUBE_SIZE: f64 = 40.0;
#[param]
const TUBE_WALL: f64 = 4.0;
#[param]
const BEAM_H: f64 = 100.0;

pub fn sq() -> Part {
    Part::new("sq").sweep(
        "beam",
        Profile::square_tube(TUBE_SIZE, TUBE_WALL, 0.0),
        [[0.0, 0.0, 0.0], [0.0, 0.0, 100.0]],
    )
}

pub fn ibeam() -> Part {
    Part::new("ibeam").sweep(
        "beam",
        Profile::i_beam(BEAM_H, 60.0, 6.0, 8.0),
        [[0.0, 0.0, 0.0], [0.0, 0.0, 100.0]],
    )
}
"#;

    let base = eval_rust_dsl(source).expect("base eval_rust_dsl");
    assert!(
        base.document
            .bindings
            .keys()
            .any(|k| k.starts_with("sq/beam.source.params.points[")),
        "square_tube with #[param] must emit outer point bindings in lowered Document: {:?}",
        base.document.bindings.keys().collect::<Vec<_>>()
    );
    assert!(
        base.document
            .bindings
            .keys()
            .any(|k| k.starts_with("sq/beam.source.params.holes[0][")),
        "square_tube with #[param] must emit inner hole bindings in lowered Document: {:?}",
        base.document.bindings.keys().collect::<Vec<_>>()
    );
    assert!(
        base.document
            .bindings
            .keys()
            .any(|k| k.starts_with("ibeam/beam.source.params.points[")),
        "i_beam with #[param] must emit point bindings in lowered Document: {:?}",
        base.document.bindings.keys().collect::<Vec<_>>()
    );

    // Mutate parameters directly on the lowered Document and re-resolve bindings to confirm
    // symbolic expressions update the serialized profile coordinates in place.
    let mut doc = base.document.clone();
    doc.parameters
        .insert("TUBE_SIZE".to_owned(), "60".to_owned());
    doc.parameters
        .insert("TUBE_WALL".to_owned(), "5".to_owned());
    doc.resolve_bindings()
        .expect("resolve_bindings on lowered doc");
    let sq_rec = doc
        .program
        .iter()
        .find(|r| r.id == "sq/beam")
        .expect("sq/beam record");
    let x1 = sq_rec.params["source"]["params"]["points"][1][0]
        .as_f64()
        .expect("resolved outer corner x");
    assert!(
        (x1 - 30.0).abs() < 1e-6,
        "resolved outer half-width should update to 30.0, got {x1}"
    );
    let ix1 = sq_rec.params["source"]["params"]["holes"][0][2][0]
        .as_f64()
        .expect("resolved inner corner x");
    assert!(
        (ix1 - 25.0).abs() < 1e-6,
        "resolved inner half-width should update to 25.0 (60/2 - 5), got {ix1}"
    );

    // Override parameters and verify cross-sectional areas update accurately.
    let mut overrides = BTreeMap::new();
    overrides.insert("TUBE_SIZE".to_owned(), 60.0);
    overrides.insert("TUBE_WALL".to_owned(), 5.0);
    overrides.insert("BEAM_H".to_owned(), 120.0);

    let updated =
        eval_rust_dsl_with_overrides(source, &overrides).expect("eval_rust_dsl_with_overrides");

    let sq_body = updated
        .parts
        .iter()
        .find(|p| p.name() == "sq")
        .expect("updated sq")
        .body_with(None)
        .expect("updated sq body")
        .body;
    // 60^2 - 50^2 = 1100 mm^2
    let sq_area = try_volume(&sq_body).expect("sq vol") / 100.0;
    assert!(
        (sq_area - 1100.0).abs() < 1.0,
        "overridden square_tube area expected 1100.0, got {sq_area}"
    );

    let ibeam_body = updated
        .parts
        .iter()
        .find(|p| p.name() == "ibeam")
        .expect("updated ibeam")
        .body_with(None)
        .expect("updated ibeam body")
        .body;
    // 2*60*8 + (120 - 16)*6 = 960 + 624 = 1584 mm^2
    let ibeam_area = try_volume(&ibeam_body).expect("ibeam vol") / 100.0;
    assert!(
        (ibeam_area - 1584.0).abs() < 1.0,
        "overridden i_beam area expected 1584.0, got {ibeam_area}"
    );
}

#[test]
fn tracked_corner_radius_param_refuses_topology_boundary_and_accepts_rounded_interior() {
    // 1. Sharp-to-rounded boundary (`corner_radius == 0.0` or `<= wall`) with #[param] is explicitly refused.
    let bad_zero = r#"
use cadio_design::prelude::*;

#[param]
const R: f64 = 0.0;

pub fn sq() -> Part {
    Part::new("sq").sweep("beam", Profile::square_tube(40.0, 4.0, R), [[0.0, 0.0, 0.0], [0.0, 0.0, 50.0]])
}
"#;
    let err_zero = eval_rust_dsl(bad_zero).expect_err("tracked R=0.0 must be explicitly refused");
    assert!(
        err_zero.message.contains("corner_radius > wall"),
        "expected diagnostic mentioning corner_radius > wall, got: {}",
        err_zero.message
    );

    let bad_small = r#"
use cadio_design::prelude::*;

#[param]
const R: f64 = 3.0;

pub fn rect() -> Part {
    Part::new("rect").sweep("beam", Profile::rect_tube(60.0, 40.0, 4.0, R), [[0.0, 0.0, 0.0], [0.0, 0.0, 50.0]])
}
"#;
    let err_small =
        eval_rust_dsl(bad_small).expect_err("tracked R <= wall must be explicitly refused");
    assert!(
        err_small.message.contains("corner_radius > wall"),
        "expected diagnostic mentioning corner_radius > wall, got: {}",
        err_small.message
    );

    // 2. Rounded exterior + interior (`R > wall`) preserves full symbolic bindings cleanly.
    let good = r#"
use cadio_design::prelude::*;

#[param]
const R: f64 = 8.0;

pub fn sq() -> Part {
    Part::new("sq").sweep("beam", Profile::square_tube(40.0, 3.0, R), [[0.0, 0.0, 0.0], [0.0, 0.0, 50.0]])
}
"#;
    let evaluated = eval_rust_dsl(good).expect("tracked R > wall must succeed");
    assert!(
        evaluated
            .document
            .bindings
            .keys()
            .any(|k| k.starts_with("sq/beam.source.params.arcs[")),
        "rounded tube with #[param] R > wall must emit arc bindings"
    );
}

#[test]
fn profile_extrude_preserves_holes_arcs_and_round_tube_volume() {
    // Hollow square tube: 40x40, wall 4, length 100 -> hollow volume = (40^2 - 32^2)*100 = 57600 mm^3 (not solid 160000).
    let sq_plate = Profile::square_tube(40.0, 4.0, 0.0).extrude(mm(100.0));
    assert_eq!(sq_plate.holes().len(), 1);
    let sq_body = sq_plate.body().expect("extrude square_tube plate");
    assert!(validate(&sq_body).is_ok());
    let sq_vol = try_volume(&sq_body).expect("sq_plate vol");
    assert!(
        (sq_vol - 57_600.0).abs() < 1.0,
        "square_tube.extrude must be hollow (57600 mm^3), got {sq_vol}"
    );

    // Rounded rectangular tube: 60x40, wall 3, corner_radius 6, length 50 -> preserves both outer arcs and inner hole.
    let rect_plate = Profile::rect_tube(60.0, 40.0, 3.0, 6.0).extrude(mm(50.0));
    assert_eq!(rect_plate.arcs().len(), 4);
    assert_eq!(rect_plate.holes().len(), 1);
    let rect_body = rect_plate.body().expect("extrude rect_tube plate");
    assert!(validate(&rect_body).is_ok());
    let rect_vol = try_volume(&rect_body).expect("rect_plate vol");
    let expected_rect_vol = rect_plate.profile().area() * 50.0;
    assert!(
        (rect_vol - expected_rect_vol).abs() / expected_rect_vol < 1e-3,
        "rect_tube.extrude volume mismatch: got {rect_vol}, expected {expected_rect_vol}"
    );

    // Hollow round tube: OD 40, wall 3, length 80 -> hollow volume = pi*(20^2 - 17^2)*80.
    let round_plate = Profile::round_tube(40.0, 3.0).extrude(mm(80.0));
    let round_body = round_plate.body().expect("extrude round_tube plate");
    assert!(validate(&round_body).is_ok());
    let round_vol = try_volume(&round_body).expect("round_plate vol");
    let expected_round_vol = PI * (20.0 * 20.0 - 17.0 * 17.0) * 80.0;
    assert!(
        (round_vol - expected_round_vol).abs() / expected_round_vol < 1e-3,
        "round_tube.extrude volume mismatch: got {round_vol}, expected {expected_round_vol}"
    );
}
