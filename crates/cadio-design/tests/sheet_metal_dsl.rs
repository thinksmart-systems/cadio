//! Behavioral integration tests for `cadio-design::sheet_metal`, `eval_rust_dsl`,
//! and rule-gated `Checked::export_flat_pattern_dxf`.

use std::collections::BTreeMap;

use cadio_design::export::Checked;
use cadio_design::manifest::FailOn;
use cadio_design::prelude::*;
use cadio_design::rules::{Context, Status, check};
use cadio_design::{eval_rust_dsl, mm};
use cadio_exchange::dxf::{DxfEntity, read_dxf_str};
use cadio_kernel::sheet_metal::{bend_allowance, outside_setback};
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_model::{Tolerance, Unit};

#[test]
fn u_channel_rust_dsl_lowers_validates_and_exports_checked_flat_pattern_dxf() {
    let source = r#"
use cadio_design::prelude::*;

pub fn u_channel() -> SheetMetal {
    SheetMetal::base_flange("u_channel", 100.0.mm(), 50.0.mm(), 2.0.mm())
        .material(Material::Aluminum)
        .k_factor(0.40)
        .inside_radius(3.0.mm())
        .edge_flange("left", "neg_x", 90.0.deg(), 40.0.mm())
        .edge_flange("right", "pos_x", 90.0.deg(), 40.0.mm())
        .corner_relief(ReliefKind::Rectangular)
        .rule(Rule::MinWall(mm(1.5)))
}
"#;

    let eval = eval_rust_dsl(source).expect("evaluate U-channel Rust DSL");
    assert_eq!(eval.parts.len(), 1);
    let part = &eval.parts[0];
    assert_eq!(part.name(), "u_channel");

    // Check deterministic lowering to canonical sheet metal commands.
    let commands: Vec<&str> = eval
        .document
        .program
        .iter()
        .map(|r| r.command.as_str())
        .collect();
    assert_eq!(
        commands,
        vec![
            cadio_model::commands::SHEET_BASE_FLANGE,
            cadio_model::commands::SHEET_EDGE_FLANGE,
            cadio_model::commands::SHEET_EDGE_FLANGE,
            cadio_model::commands::SHEET_CORNER_RELIEF,
        ]
    );

    // Evaluate closed 3D solid via Part::body() and check rules.
    let body = part.body().expect("build 3D U-channel body");
    cadio_kernel::validate::validate(&body).expect("U-channel B-Rep validates");
    let tris = tessellate(&body, Tolerance::default()).expect("tessellate");
    assert!(is_closed(&tris), "U-channel mesh must be closed");

    let mut bodies = BTreeMap::new();
    bodies.insert(part.name().to_owned(), body);
    let ctx = Context {
        kernel: cadio_kernel::VERSION.to_owned(),
        units: Unit::Millimetre,
        tolerance: Tolerance::default(),
    };
    let report = check(&eval.parts, &bodies, &[], &ctx);
    assert_eq!(
        report.status(),
        Status::Passed,
        "report:\n{}",
        report.text()
    );

    let checked = Checked::new(
        &eval.parts,
        &bodies,
        &report,
        &[FailOn::RuleFail, FailOn::UnallowedRefusal],
        Unit::Millimetre,
    )
    .expect("checked design");

    let dir = std::env::temp_dir().join(format!("cadio-sm-dsl-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let written = checked
        .export_flat_pattern_dxf(&dir)
        .expect("export gated flat-pattern DXF");
    assert_eq!(written.len(), 1);
    let dxf_text = std::fs::read_to_string(&written[0]).expect("read dxf");
    assert!(dxf_text.is_ascii());
    assert!(dxf_text.contains("AC1009"));
    assert!(dxf_text.contains("OUTER_CUT"));
    assert!(dxf_text.contains("RELIEF_CUT"));
    assert!(dxf_text.contains("BEND_UP"));
    assert!(dxf_text.contains("DIMENSIONS"));

    // Closed-form U-channel flat span: (100 - 2*OSSB) + 2*BA + 2*(40 - OSSB) = 180 - 4*OSSB + 2*BA.
    let ossb = outside_setback(90.0, 3.0, 2.0);
    let ba = bend_allowance(90.0, 3.0, 2.0, 0.40);
    let expected_span = 100.0 + 2.0 * 40.0 - 4.0 * ossb + 2.0 * ba;
    let parsed = read_dxf_str(&dxf_text).expect("round-trip DXF R12");
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    for entity in &parsed.entities {
        if entity.layer() == "OUTER_CUT" {
            match *entity {
                DxfEntity::Line { start, end, .. } => {
                    min_x = min_x.min(start[0]).min(end[0]);
                    max_x = max_x.max(start[0]).max(end[0]);
                }
                DxfEntity::Arc { center, radius, .. } => {
                    min_x = min_x.min(center[0] - radius);
                    max_x = max_x.max(center[0] + radius);
                }
                _ => {}
            }
        }
    }
    let measured_span = max_x - min_x;
    assert!(
        (measured_span - expected_span).abs() <= 1e-3,
        "DXF unfolded span {measured_span} != closed-form {expected_span}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn invalid_sheet_metal_declarations_and_failing_rules_refuse_cleanly() {
    // 1. K-factor outside (0, 1]
    let bad_k = SheetMetal::base_flange("bad_k", 80.0.mm(), 40.0.mm(), 2.0.mm())
        .k_factor(1.2)
        .edge_flange("f1", "pos_x", 90.0.deg(), 25.0.mm());
    let err = bad_k.try_lower().expect_err("K > 1 must refuse");
    assert_eq!(err.parameter, "k_factor");
    assert!(err.feature.contains("bad_k"));

    // 2. Non-positive thickness
    let bad_t = SheetMetal::base_flange("bad_t", 80.0.mm(), 40.0.mm(), 0.0.mm());
    let err = bad_t.try_lower().expect_err("t <= 0 must refuse");
    assert_eq!(err.parameter, "thickness_mm");

    // 3. Unresolved edge selector
    let bad_edge = SheetMetal::base_flange("bad_edge", 80.0.mm(), 40.0.mm(), 2.0.mm()).edge_flange(
        "f1",
        "nonexistent_edge",
        90.0.deg(),
        25.0.mm(),
    );
    let err = bad_edge.try_lower().expect_err("unknown edge must refuse");
    assert_eq!(err.parameter, "edge");
    assert!(err.feature.contains("f1"));

    // 4. Failing Rule::MinWall blocks Checked construction and leaves zero partial DXF written.
    let failing = SheetMetal::base_flange("thin_bracket", 100.0.mm(), 50.0.mm(), 1.5.mm())
        .k_factor(0.40)
        .inside_radius(2.0.mm())
        .edge_flange("wing", "pos_x", 90.0.deg(), 30.0.mm())
        .rule(Rule::MinWall(mm(3.0)));
    let part = failing.to_part().expect("valid geometry");
    let body = part.body().expect("build body");
    let mut bodies = BTreeMap::new();
    bodies.insert(part.name().to_owned(), body);
    let ctx = Context {
        kernel: cadio_kernel::VERSION.to_owned(),
        units: Unit::Millimetre,
        tolerance: Tolerance::default(),
    };
    let report = check(std::slice::from_ref(&part), &bodies, &[], &ctx);
    assert_eq!(report.status(), Status::Failed);
    let gate = Checked::new(
        &[part],
        &bodies,
        &report,
        &[FailOn::RuleFail, FailOn::UnallowedRefusal],
        Unit::Millimetre,
    );
    assert!(
        gate.is_err(),
        "failing MinWall rule must block Checked flat-pattern export"
    );
}

#[test]
fn bend_allowance_and_deduction_overrides_solve_exact_k_factor() {
    // For R_i=3, t=2, theta=90, K=0.40 -> BA = (pi/2)*3.8 = 5.969026041820607
    let target_ba = bend_allowance(90.0, 3.0, 2.0, 0.40);
    let sm = SheetMetal::base_flange("ba_bracket", 100.0.mm(), 50.0.mm(), 2.0.mm())
        .inside_radius(3.0.mm())
        .edge_flange("wing", "pos_x", 90.0.deg(), 40.0.mm())
        .with_bend_allowance(mm(target_ba));
    let table = sm.bend_table().expect("bend table");
    assert_eq!(table.len(), 1);
    assert!((table[0].k_factor - 0.40).abs() < 1e-9);
    assert!((table[0].bend_allowance_mm - target_ba).abs() < 1e-9);
}
