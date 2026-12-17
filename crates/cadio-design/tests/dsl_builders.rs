#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::{Path, PathBuf};
use std::process::Command;

use cadio_design::{
    ArcTarget, Assembly, Manifest, Part, Placement, Plane, Sketch, emit_with_assemblies,
    lift_document, locate_statements, mm, remove_feature, rename_identity, replace_literal,
};
use cadio_kernel::mass::volume;
use cadio_model::{Document, Unit};

#[test]
fn sketch_builder_supports_all_nine_constraints_and_lowers_deterministically() {
    let build = || {
        Part::new("bracket")
            .sketch(
                "frame",
                Sketch::on(Plane::XY)
                    .named("Outer Frame")
                    .at(mm(2.0))
                    .closed_loop([
                        [0.0, 0.0],
                        [40.0, 0.0],
                        [40.0, 20.0],
                        [20.0, 20.0],
                        [0.0, 20.0],
                    ])
                    .arc(2, [30.0, 28.0])
                    .hole([[10.0, 5.0], [10.0, 15.0], [20.0, 15.0], [20.0, 5.0]])
                    .constrain(|c| {
                        c.fixed(0, 0.0, 0.0)
                            .horizontal(0)
                            .vertical(1)
                            .distance(0, 1, 40.0)
                            .parallel(0, 3)
                            .perpendicular(0, 1)
                            .equal(1, 4)
                            .concentric(2, ArcTarget::sketch_arc(2))
                            .concentric_circle(2, 0, [30.0, 20.0])
                            .tangent(3, 2)
                            .radius(2, 12.5);
                    })
                    .extrude(mm(3.0), 5.0),
            )
            .sketch(
                "sym_tab",
                Sketch::xz()
                    .points([[0.0, 0.0], [10.0, 0.0], [10.0, 5.0], [0.0, 5.0]])
                    .extrude_symmetric(4.0),
            )
    };

    let p1 = build();
    let p2 = build();
    assert_eq!(p1.text(Unit::Millimetre), p2.text(Unit::Millimetre));

    let records = p1.lower();
    assert_eq!(records.len(), 3);
    assert_eq!(records[0].id, "bracket/frame");
    assert_eq!(records[0].command, "doc.create_profile");
    assert_eq!(records[0].params["at"], 2.0);
    assert_eq!(records[0].params["below"], 3.0);
    assert_eq!(records[0].params["above"], 5.0);
    assert_eq!(records[0].params["plane"], "xy");
    assert_eq!(records[0].params["name"], "Outer Frame");

    assert_eq!(records[1].id, "bracket/frame#constraints");
    assert_eq!(records[1].command, "doc.set_constraints");
    assert_eq!(records[1].params["id"], "bracket/frame");
    assert_eq!(
        records[1].resolved.get("target"),
        Some(&vec!["bracket/frame".to_owned()])
    );
    let constraints = records[1].params["constraints"]
        .as_array()
        .expect("constraints array");
    assert_eq!(constraints.len(), 11);
    let kinds: Vec<&str> = constraints
        .iter()
        .filter_map(|c| c["kind"].as_str())
        .collect();
    assert_eq!(
        kinds,
        vec![
            "fixed",
            "horizontal",
            "vertical",
            "distance",
            "parallel",
            "perpendicular",
            "equal",
            "concentric",
            "concentric",
            "tangent",
            "radius",
        ]
    );
    assert_eq!(constraints[7]["b"], serde_json::json!({ "sketch_arc": 2 }));
    assert_eq!(
        constraints[8]["b"],
        serde_json::json!({ "projected_circle": { "index": 0, "center": { "x": 30.0, "y": 20.0 } } })
    );
    assert_eq!(
        constraints[10],
        serde_json::json!({ "kind": "radius", "arc": 2, "value": 12.5 })
    );

    assert_eq!(records[2].id, "bracket/sym_tab");
    assert_eq!(records[2].params["plane"], "xz");
    assert_eq!(records[2].params["below"], 2.0);
    assert_eq!(records[2].params["above"], 2.0);

    // Round-trip lift preserves all 11 constraints and coalesces `frame` + `frame#constraints`.
    let doc = p1.program(Unit::Millimetre);
    let lifted = lift_document(&doc);
    assert!(lifted.is_complete(), "unlifted: {:?}", lifted.unlifted);
    assert!(lifted.source.contains("ArcTarget::SketchArc(2)"));
    assert!(lifted.source.contains("ArcTarget::ProjectedCircle"));
    assert!(lifted.source.contains(".tangent(3, 2)"));
    assert!(lifted.source.contains(".radius(2, 12.5)"));
}

#[test]
fn l1_builders_build_bodies_and_round_trip_through_lift_document() {
    let cyl_part = Part::new("fastener")
        .cylinder_named("bolt", "M3x10", 1.5, 10.0)
        .hide("hide_bolt", "bolt", true);
    let cyl_body = cyl_part.body().expect("cylinder builds");
    let expected_cyl_vol = std::f64::consts::PI * 1.5 * 1.5 * 10.0;
    assert!(
        (volume(&cyl_body) - expected_cyl_vol).abs() < 1e-3,
        "got {}",
        volume(&cyl_body)
    );

    let slot_part = Part::new("link").slot("slot1", 20.0, 6.0, 4.0);
    let slot_body = slot_part.body().expect("slot builds");
    assert!(volume(&slot_body) > 0.0);

    let rev_part = Part::new("flange")
        .revolve_named("ring", "Coupling Flange", 10.0, 30.0, 30.0, 10.0)
        .place_feature(
            "move",
            "ring",
            Placement::at(mm(0.0), mm(0.0), mm(5.0)).rolled(90.0),
        );
    let rev_body = rev_part.body().expect("revolve + place builds");
    let expected_rev_vol = std::f64::consts::PI * (30.0_f64.powi(2) - 10.0_f64.powi(2)) * 10.0;
    assert!(
        (volume(&rev_body) - expected_rev_vol).abs() < 1.0,
        "got {}",
        volume(&rev_body)
    );

    let holed_plate = Part::new("plate")
        .box_("base", 40.0, 40.0, 2.0, 2.0)
        .cut_hole("bore", "base", 5.0);
    let holed_body = holed_plate.body().expect("box + cut_hole builds");
    let expected_plate_vol = 40.0 * 40.0 * 4.0 - std::f64::consts::PI * 25.0 * 4.0;
    assert!(
        (volume(&holed_body) - expected_plate_vol).abs() < 1e-3,
        "got {}",
        volume(&holed_body)
    );

    let manifest = Manifest::parse("[project]\nname = \"combo\"\nunits = \"mm\"\n").unwrap();
    let asm = Assembly::new("asm")
        .place("fastener", Placement::origin(), 1)
        .unwrap();
    let doc = emit_with_assemblies(&[holed_plate, cyl_part], &[asm], &manifest).unwrap();
    let lifted = lift_document(&doc);
    assert!(lifted.is_complete(), "unlifted: {:?}", lifted.unlifted);
    assert!(
        lifted
            .source
            .contains(".box_(\"base\", 40.0, 40.0, 2.0, 2.0)")
    );
    assert!(lifted.source.contains(".cut_hole(\"bore\", \"base\", 5.0)"));
    assert!(
        lifted
            .source
            .contains(".cylinder_named(\"bolt\", \"M3x10\", 1.5, 10.0)")
    );
    assert!(
        lifted
            .source
            .contains(".hide(\"hide_bolt\", \"bolt\", true)")
    );
}

#[test]
fn lifted_nema17_project_compiles_via_cargo_check() {
    let path = Path::new_from_manifest("../../examples/benchmarks/nema17_bracket.cadio");
    let text = std::fs::read_to_string(&path).expect("read nema17_bracket.cadio");
    let doc = Document::parse(&text).expect("parse nema17_bracket.cadio");
    let lifted = lift_document(&doc);
    assert!(lifted.is_complete());

    let scratch = std::env::temp_dir().join(format!("cadio-lifted-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let crates_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    lifted
        .write_project(&scratch, &crates_root)
        .expect("write_project");
    let workspace_lock = crates_root.join("Cargo.lock");
    if workspace_lock.is_file() {
        let _ = std::fs::copy(&workspace_lock, scratch.join("Cargo.lock"));
    }

    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| scratch.join("target"));
    let output = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned()))
        .arg("check")
        .arg("--offline")
        .arg("--quiet")
        .current_dir(&scratch)
        .env("CARGO_TARGET_DIR", &target_dir)
        .env_remove("RUSTC_WRAPPER")
        .output()
        .expect("cargo check");
    assert!(
        output.status.success(),
        "lifted nema17_bracket project must compile cleanly:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn source_edits_work_on_l1_and_l2_statements() {
    let src = r#"use cadio_design::{Part, Plane, Sketch};

pub fn bracket() -> Part {
    Part::new("bracket")
        .sketch(
            "frame",
            Sketch::on(Plane::XY)
                .closed_loop([[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]])
                .extrude(2.0, 2.0),
        )
        .box_("plate", 30.0, 30.0, 1.5, 1.5)
        .cut_hole("bore", "plate", 4.0)
}
"#;
    let stmts = locate_statements(src).expect("locate statements");
    assert_eq!(stmts.len(), 3);
    assert_eq!(stmts[0].feature, "frame");
    assert_eq!(stmts[1].feature, "plate");
    assert_eq!(stmts[2].feature, "bore");

    let edited = replace_literal(src, "bracket", "plate", "30.0", "35.0").expect("replace");
    assert!(edited.contains(".box_(\"plate\", 35.0, 30.0, 1.5, 1.5)"));

    let removed = remove_feature(&edited, "bracket", "bore").expect("remove");
    assert!(!removed.contains("cut_hole"));
    assert!(syn::parse_file(&removed).is_ok());

    let renamed = rename_identity(&removed, "bracket", "mount").expect("rename");
    assert!(renamed.contains("Part::new(\"mount\")"));
}

#[test]
fn part_param_and_bind_round_trip_evaluate_and_build() {
    let part = Part::new("plate")
        .param("base_w", "25")
        .param("plate_w", "base_w * 2")
        .param("hole_r", "sqrt(base_w) + 1")
        .box_("body", 10.0, 20.0, 2.0, 2.0)
        .cut_hole("bore", "body", 2.0)
        .bind("body.width", "plate_w + 10")
        .bind("bore.radius", "hole_r");

    // `Part::body()` evaluates parameters and applies bindings before building geometry.
    let body = part.body().expect("parameterized plate builds");
    let expected_vol = 60.0 * 20.0 * 4.0 - std::f64::consts::PI * 6.0 * 6.0 * 4.0;
    assert!(
        (volume(&body) - expected_vol).abs() < 1e-2,
        "expected {expected_vol}, got {}",
        volume(&body)
    );

    let text = part.text(Unit::Millimetre);
    assert!(text.contains("! param base_w = 25\n"), "{text}");
    assert!(text.contains("! param plate_w = base_w * 2\n"), "{text}");
    assert!(
        text.contains("! bind plate/body.width = plate_w + 10\n"),
        "{text}"
    );
    assert!(
        text.contains("! bind plate/bore.radius = hole_r\n"),
        "{text}"
    );

    let mut reparsed = Document::parse(&text).expect("parameterized document parses");
    let eval = reparsed.evaluate_parameters().expect("evaluate_parameters");
    assert_eq!(eval["base_w"], 25.0);
    assert_eq!(eval["plate_w"], 50.0);
    assert_eq!(eval["hole_r"], 6.0);

    let resolved = reparsed.resolve_bindings().expect("resolve_bindings");
    assert_eq!(resolved["plate/body.width"], 60.0);
    assert_eq!(resolved["plate/bore.radius"], 6.0);
    assert_eq!(reparsed.program[0].params["width"], 60.0);
    assert_eq!(reparsed.program[1].params["radius"], 6.0);
}

#[test]
fn invalid_parameters_and_radius_constraints_refuse_cleanly_before_build() {
    let cyclic = Part::new("bad_cycle")
        .param("a", "b + 1")
        .param("b", "a + 1")
        .box_("base", 10.0, 10.0, 1.0, 1.0);
    let err = cyclic.validate().expect_err("cyclic params must refuse");
    assert!(err.contains("cycle"), "unexpected error: {err}");
    let refusal = cyclic
        .body()
        .expect_err("cyclic params must refuse before build");
    assert!(refusal.reason.contains("cycle"), "got {refusal:?}");

    let malformed = Part::new("bad_syntax")
        .param("w", "10 +")
        .box_("base", 10.0, 10.0, 1.0, 1.0);
    assert!(malformed.try_program(Unit::Millimetre).is_err());

    let non_positive_radius = Part::new("bad_radius").sketch(
        "arc_plate",
        Sketch::xy()
            .closed_loop([[0.0, 0.0], [20.0, 0.0], [20.0, 20.0]])
            .arc(1, [25.0, 10.0])
            .constrain(|c| {
                c.radius(1, -3.0);
            })
            .extrude(1.0, 1.0),
    );
    let err = non_positive_radius
        .validate()
        .expect_err("negative radius must refuse");
    assert!(err.contains("radius"), "unexpected error: {err}");
    let refusal = non_positive_radius
        .body()
        .expect_err("negative radius must refuse before build");
    assert!(refusal.reason.contains("radius"), "got {refusal:?}");

    let nan_radius = Part::new("nan_radius").sketch(
        "arc_plate",
        Sketch::xy()
            .closed_loop([[0.0, 0.0], [20.0, 0.0], [20.0, 20.0]])
            .arc(1, [25.0, 10.0])
            .constrain(|c| {
                c.radius(1, f64::NAN);
            })
            .extrude(1.0, 1.0),
    );
    assert!(nan_radius.validate().is_err());
    assert!(nan_radius.body().is_err());
}

trait PathExt {
    fn new_from_manifest(rel: &str) -> PathBuf;
}

impl PathExt for std::path::Path {
    fn new_from_manifest(rel: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
    }
}
