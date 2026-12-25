#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use cadio_design::{
    Assembly, LiftedDesign, LiftedLineLink, LiftedLiteralLink, Manifest, MateKind, Part, Placement,
    TopologyAnchor, UnliftedRecord, emit_with_assemblies, lift_document, locate_statements, mm,
    replace_literal,
};
use cadio_model::commands::{
    BOOLEAN, BooleanParams, CREATE_BODY, CREATE_PROFILE, CreateBodyParams, CreateProfileParams,
    DIMENSION, DimensionParams, FILLET, FIT, FilletParams, FitParams, MATE, MateParams, OCCURRENCE,
    OccurrenceParams, ProfileArc, ProfileDimension, SHELL, ShellParams,
};
use cadio_model::{Document, DocumentId, Record, Unit};
use serde_json::json;

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "cadio-design-lift-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn assert_literal_links_exact(lifted: &LiftedDesign) {
    for lit in &lifted.literal_links {
        assert_eq!(
            &lifted.source[lit.byte_start..lit.byte_end],
            lit.literal,
            "byte span mismatch for {lit:?}"
        );
        let parsed: f64 = lit
            .literal
            .parse()
            .unwrap_or_else(|e| panic!("literal `{}` failed to parse: {e}", lit.literal));
        assert!(
            (parsed - lit.value).abs() < 1e-4,
            "literal value mismatch: parsed={parsed} expected={}",
            lit.value
        );
    }
    for pair in lifted.literal_links.windows(2) {
        assert!(
            (pair[0].line, pair[0].byte_start) < (pair[1].line, pair[1].byte_start),
            "literal_links must be strictly ordered: {pair:?}"
        );
    }
}

#[test]
fn lifts_complete_typed_document_with_links_and_scaffolds_project() {
    let mut doc = Document::new(
        DocumentId::new("sensor-housing").expect("id"),
        "Sensor Housing",
        Unit::Millimetre,
    );
    doc.push(Record::new(
        "chassis/base",
        CREATE_BODY,
        serde_json::to_value(CreateBodyParams {
            width: 80.0,
            height: 60.0,
            below: 2.0,
            above: 10.0,
            name: None,
            plane: None,
        })
        .expect("json"),
    ));
    doc.push(Record::new(
        "chassis/boss",
        CREATE_PROFILE,
        serde_json::to_value(CreateProfileParams {
            projections: Vec::new(),
            points: vec![[12.0, 0.0], [-12.0, 0.0]],
            arcs: vec![
                ProfileArc {
                    after: 0,
                    through: [0.0, 12.0],
                },
                ProfileArc {
                    after: 1,
                    through: [0.0, -12.0],
                },
            ],
            dimensions: vec![ProfileDimension {
                segment: 0,
                kind: "radius".to_owned(),
                value: 12.0,
            }],
            holes: Vec::new(),
            width: 24.0,
            height: 24.0,
            below: 1.0,
            above: 8.0,
            plane: Some("xy".to_owned()),
            at: 10.0,
            name: None,
        })
        .expect("json"),
    ));
    doc.push(Record::new(
        "chassis/merged",
        BOOLEAN,
        serde_json::to_value(BooleanParams {
            a: "chassis/base".to_owned(),
            b: "chassis/boss".to_owned(),
            operation: "union".to_owned(),
            ..Default::default()
        })
        .expect("json"),
    ));
    doc.push(Record::new(
        "chassis/edge_round",
        FILLET,
        serde_json::to_value(FilletParams::new("chassis/merged", None, 1.5)).expect("json"),
    ));
    doc.push(Record::new(
        "chassis/dim_w",
        DIMENSION,
        serde_json::to_value(DimensionParams {
            id: "chassis/boss".to_owned(),
            segment: 0,
            kind: "radius".to_owned(),
            value: 12.0,
        })
        .expect("json"),
    ));
    doc.push(Record::new(
        "chassis/hollow",
        SHELL,
        serde_json::to_value(ShellParams {
            id: "chassis/edge_round".to_owned(),
            wall: 2.0,
            open: Some("top".to_owned()),
            ..Default::default()
        })
        .expect("json"),
    ));
    doc.push(Record::new(
        "chassis_inst#1",
        OCCURRENCE,
        serde_json::to_value(OccurrenceParams {
            assembly_path: Vec::new(),
            definition: "chassis/hollow".to_owned(),
            x: 15.0,
            y: -5.0,
            z: 2.5,
            spin: 90.0,
            tilt: 0.0,
            roll: 0.0,
            quantity: 2,
            unit: None,
            grounded: false,
            flexible: false,
        })
        .expect("json"),
    ));
    doc.push(Record::new(
        "fit/1",
        FIT,
        serde_json::to_value(FitParams {
            a: "chassis_inst#1".to_owned(),
            b: "chassis/hollow".to_owned(),
            declared: 0.2,
            tolerance: 0.05,
        })
        .expect("json"),
    ));

    let lifted: LiftedDesign = lift_document(&doc);
    assert!(
        lifted.is_complete(),
        "expected complete lift, got unlifted: {:?}",
        lifted.unlifted
    );
    assert!(lifted.unlifted.is_empty());
    assert!(
        lifted
            .source
            .contains(".box_(\"base\", 80.0, 60.0, 2.0, 10.0)")
    );
    assert!(lifted.source.contains(".sketch("));
    assert!(lifted.source.contains("Sketch::on(Plane::XY)"));
    assert!(
        lifted
            .source
            .contains(".union(\"merged\", \"base\", \"boss\")")
    );
    assert!(
        lifted
            .source
            .contains(".fillet(\"edge_round\", \"merged\", 1.5)")
    );
    assert!(
        lifted
            .source
            .contains(".dimension(\"dim_w\", \"boss\", 0, \"radius\", 12.0)")
    );
    assert!(
        lifted
            .source
            .contains(".shell(\"hollow\", \"edge_round\", 2.0, \"top\")")
    );
    assert!(lifted.source.contains("Assembly::new"));
    assert!(lifted.source.contains(".turned(90.0)"));
    assert!(
        lifted
            .source
            .contains(".fit(\"assembly/chassis/hollow#1\", \"chassis/hollow\"")
    );
    assert!(!lifted.source.contains("Command::CreateProfile"));
    assert!(!lifted.source.contains("arcs: Vec::new()"));
    assert!(
        !lifted
            .source
            .contains(".expect(\"valid unique feature id\")")
    );

    assert_literal_links_exact(&lifted);

    let stmts = locate_statements(&lifted.source).expect("generated Rust DSL must parse via syn");
    assert!(
        stmts
            .iter()
            .any(|s| s.part == "chassis" && s.feature == "base"),
        "missing chassis/base statement in {stmts:?}"
    );
    assert!(
        stmts
            .iter()
            .any(|s| s.part == "chassis" && s.feature == "hollow"),
        "missing chassis/hollow statement in {stmts:?}"
    );

    let fillet_link: &LiftedLineLink = lifted
        .line_links
        .iter()
        .find(|link| link.record_index == 3)
        .expect("line link for fillet record");
    assert_eq!(fillet_link.record_id, "chassis/edge_round");
    assert!(
        fillet_link
            .entity_ids
            .contains(&"chassis/edge_round".to_owned())
    );

    let width_lit: &LiftedLiteralLink = lifted
        .literal_links
        .iter()
        .find(|lit| lit.record_index == 0 && lit.json_key == "width")
        .expect("width literal link");
    assert!((width_lit.value - 80.0).abs() < 1e-9);

    let dir = temp_dir("complete");
    let crates_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let written = lifted
        .write_project(&dir, &crates_root)
        .expect("write_project");
    assert_eq!(written.len(), 4);
    assert!(dir.join("Cadio.toml").is_file());
    assert!(dir.join("Cargo.toml").is_file());
    assert!(dir.join("src/lib.rs").is_file());
    assert!(dir.join("src/bin/design.rs").is_file());

    let err = lifted
        .write_project(&dir, &crates_root)
        .expect_err("must refuse overwriting existing Cadio.toml");
    assert_eq!(err.kind(), ErrorKind::AlreadyExists);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lifts_mixed_document_with_explicit_unlifted_records() {
    let mut doc = Document::new(
        DocumentId::new("mixed-bracket").expect("id"),
        "Mixed Bracket",
        Unit::Millimetre,
    );
    doc.push(Record::new(
        "f1",
        CREATE_BODY,
        json!({ "width": 40.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    ));
    doc.push(Record::new(
        "h1",
        "doc.set_constraints",
        json!({ "id": "f1", "constraints": [{ "kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0 }] }),
    ));
    doc.push(Record::new(
        "f2",
        "doc.cut_hole",
        json!({ "id": "f1", "radius": 4.0, "x": 0.0, "y": 0.0 }),
    ));
    doc.push(Record::new(
        "f3",
        "doc.sweep",
        json!({ "on": "f1", "path": [[0.0, 0.0, 0.0], [0.0, 0.0, 10.0]] }),
    ));

    let lifted = lift_document(&doc);
    assert!(!lifted.is_complete());
    assert_eq!(lifted.unlifted.len(), 1);
    assert_eq!(
        lifted.unlifted[0],
        UnliftedRecord {
            record_index: 3,
            record_id: "f3".to_owned(),
            command: "doc.sweep".to_owned(),
            reason: lifted.unlifted[0].reason.clone(),
        }
    );
    assert!(lifted.source.contains(".set_constraints(\"h1\", \"f1\""));
    assert!(lifted.source.contains(".cut_hole(\"f2\", \"f1\", 4.0)"));
    assert!(lifted.source.contains("// unlifted: f3 doc.sweep"));
    let stmts =
        locate_statements(&lifted.source).expect("parses cleanly with inline unlifted notes");
    assert!(stmts.iter().any(|s| s.feature == "f1"));
    assert!(stmts.iter().any(|s| s.feature == "f2"));
    assert!(
        lifted
            .line_links
            .iter()
            .any(|l| l.record_index == 3 && l.entity_ids.contains(&"f3".to_owned()))
    );
}

#[test]
fn lifts_nema17_bracket_completely_into_coalesced_l1_l2_dsl() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/benchmarks/nema17_bracket.cadio");
    let text = std::fs::read_to_string(&path).expect("read nema17_bracket.cadio");
    let doc = Document::parse(&text).expect("parse nema17_bracket.cadio");

    let lifted = lift_document(&doc);
    assert!(
        lifted.is_complete(),
        "nema17_bracket must lift completely, got unlifted: {:?}",
        lifted.unlifted
    );
    assert!(lifted.unlifted.is_empty());

    // Zero verbose DTO structs / boilerplate.
    assert!(!lifted.source.contains("Command::CreateProfile"));
    assert!(!lifted.source.contains("CreateBodyParams"));
    assert!(!lifted.source.contains("arcs: Vec::new()"));
    assert!(
        !lifted
            .source
            .contains(".expect(\"valid unique feature id\")")
    );

    // Coalesced L2 sketch + constraints + L1 features + assembly.
    assert!(lifted.source.contains("Sketch::on(Plane::XY)"));
    assert!(lifted.source.contains(".named(\"L-Bracket Frame\")"));
    assert!(lifted.source.contains(".constrain(|c| {"));
    assert!(lifted.source.contains("c.fixed(0, 0.0, 0.0)"));
    assert!(lifted.source.contains(".distance(0, 1, 42.3)"));
    assert!(lifted.source.contains(".extrude(21.15, 21.15)"));
    assert!(lifted.source.contains(".fillet(\"h3\", \"f1\", 1.5)"));
    assert!(
        lifted
            .source
            .contains(".box_named(\"f2\", \"NEMA-17 Pilot Faceplate\", 42.3, 42.3, 2.5, 2.5)")
    );
    assert!(lifted.source.contains(".cut_hole(\"h5\", \"f2\", 11.0)"));
    assert!(lifted.source.contains(
        ".place_feature(\"h6\", \"f2\", Placement::at(mm(-2.5), mm(27.15), mm(0.0)).rolled(90.0))"
    ));
    assert!(
        lifted
            .source
            .contains(".cylinder_named(\"f3\", \"M3x10 Mounting Bolt\", 1.5, 10.0)")
    );
    assert!(lifted.source.contains(".hide(\"h8\", \"f3\", true)"));
    assert_eq!(
        lifted
            .source
            .matches("assembly.place(\"document/f3\"")
            .count(),
        4
    );

    // Line links cover every record and map entity IDs like `f1`, `f2`, `f3`.
    for idx in 0..doc.program.len() {
        assert!(
            lifted.line_links.iter().any(|l| l.record_index == idx),
            "missing line_link for record {idx}"
        );
    }
    assert!(
        lifted
            .line_links
            .iter()
            .any(|l| l.record_index == 0 && l.entity_ids.contains(&"f1".to_owned()))
    );
    assert!(
        lifted
            .line_links
            .iter()
            .any(|l| l.record_index == 1 && l.entity_ids.contains(&"f1".to_owned()))
    );
    assert!(
        lifted
            .line_links
            .iter()
            .any(|l| l.record_index == 3 && l.entity_ids.contains(&"f2".to_owned()))
    );
    assert!(
        lifted
            .line_links
            .iter()
            .any(|l| l.record_index == 6 && l.entity_ids.contains(&"f3".to_owned()))
    );

    // Literal links cover sketch extrude, constraints, box, cut_hole, place, cylinder, occurrences.
    assert_literal_links_exact(&lifted);
    assert!(
        lifted.literal_links.iter().any(|l| l.record_index == 0
            && l.json_key == "below"
            && (l.value - 21.15).abs() < 1e-9)
    );
    assert!(
        lifted
            .literal_links
            .iter()
            .any(|l| l.record_index == 1 && l.json_key == "value" && (l.value - 42.3).abs() < 1e-9)
    );
    assert!(
        lifted.literal_links.iter().any(|l| l.record_index == 4
            && l.json_key == "radius"
            && (l.value - 11.0).abs() < 1e-9)
    );
    assert!(
        lifted
            .literal_links
            .iter()
            .any(|l| l.record_index == 5 && l.json_key == "roll" && (l.value - 90.0).abs() < 1e-9)
    );
    assert!(
        lifted
            .literal_links
            .iter()
            .any(|l| l.record_index == 6 && l.json_key == "radius" && (l.value - 1.5).abs() < 1e-9)
    );

    // `source.rs` AST locate + literal edit works cleanly on the lifted source.
    let stmts = locate_statements(&lifted.source).expect("lifted nema17 parses via syn");
    for expected in ["f1", "h3", "f2", "h5", "h6", "f3", "h8"] {
        assert!(
            stmts.iter().any(|s| s.feature == expected),
            "missing statement `{expected}` in {stmts:?}"
        );
    }
    let edited = replace_literal(&lifted.source, "document", "h5", "11.0", "12.5")
        .expect("replace_literal on cut_hole");
    assert!(edited.contains(".cut_hole(\"h5\", \"f2\", 12.5)"));
}

#[test]
fn lifts_all_mechanical_benchmarks_with_zero_unlifted_records() {
    for filename in [
        "nema17_bracket.cadio",
        "flanged_coupling.cadio",
        "enclosure_shell.cadio",
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/benchmarks")
            .join(filename);
        let text = std::fs::read_to_string(&path).expect("read benchmark");
        let doc = Document::parse(&text).expect("parse benchmark");
        let lifted = lift_document(&doc);
        assert!(
            lifted.is_complete(),
            "{filename} had unlifted records: {:?}",
            lifted.unlifted
        );
        assert_literal_links_exact(&lifted);
        locate_statements(&lifted.source)
            .unwrap_or_else(|e| panic!("{filename} lifted source failed syn parse: {e}"));
    }
}

#[test]
fn lifts_empty_document_as_skeleton_part() {
    let doc = Document::new(
        DocumentId::new("empty-part").expect("id"),
        "Empty Part",
        Unit::Millimetre,
    );
    let lifted = lift_document(&doc);
    assert!(lifted.is_complete());
    assert!(lifted.unlifted.is_empty());
    assert!(lifted.source.contains("pub fn empty_part() -> Part"));
    locate_statements(&lifted.source).expect("skeleton parses");
}

#[test]
fn lifts_parameterized_document_with_let_decls_bound_exprs_and_radius_constraint() {
    let mut doc = Document::new(
        DocumentId::new("param-arc").expect("id"),
        "Parametric Arc",
        Unit::Millimetre,
    );
    // Deliberately insert in reverse dependency order to verify topological emission.
    doc.parameters
        .insert("a_width".to_owned(), "b_base * 2 + 10".to_owned());
    doc.parameters
        .insert("c_arc_r".to_owned(), "sqrt(b_base) * 3".to_owned());
    doc.parameters.insert("b_base".to_owned(), "16".to_owned());

    doc.bindings
        .insert("plate/base.width".to_owned(), "a_width".to_owned());
    doc.bindings.insert(
        "plate/profile#constraints.constraints[1].value".to_owned(),
        "c_arc_r".to_owned(),
    );

    doc.push(Record::new(
        "plate/base",
        CREATE_BODY,
        json!({ "width": 42.0, "height": 20.0, "below": 2.0, "above": 2.0 }),
    ));
    doc.push(Record::new(
        "plate/profile",
        CREATE_PROFILE,
        serde_json::to_value(CreateProfileParams {
            projections: Vec::new(),
            points: vec![[0.0, 0.0], [20.0, 0.0], [20.0, 15.0], [0.0, 15.0]],
            arcs: vec![ProfileArc {
                after: 1,
                through: [24.0, 7.5],
            }],
            dimensions: Vec::new(),
            holes: Vec::new(),
            width: 0.0,
            height: 0.0,
            below: 1.0,
            above: 3.0,
            plane: Some("xy".to_owned()),
            at: 0.0,
            name: None,
        })
        .expect("json"),
    ));
    doc.push(Record::new(
        "plate/profile#constraints",
        "doc.set_constraints",
        json!({
            "id": "plate/profile",
            "constraints": [
                { "kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0 },
                { "kind": "radius", "arc": 1, "value": 12.0 }
            ]
        }),
    ));

    let lifted = lift_document(&doc);
    assert!(lifted.is_complete(), "unlifted: {:?}", lifted.unlifted);
    assert!(lifted.unlifted.is_empty());

    // Topological `let` declarations at top of part function.
    let base_pos = lifted
        .source
        .find("let b_base: f64 = 16.0;")
        .expect("b_base decl");
    let width_pos = lifted
        .source
        .find("let a_width: f64 = b_base * 2.0 + 10.0;")
        .expect("a_width decl");
    let arc_pos = lifted
        .source
        .find("let c_arc_r: f64 = f64::sqrt(b_base) * 3.0;")
        .expect("c_arc_r decl");
    assert!(
        base_pos < width_pos && base_pos < arc_pos,
        "base parameter must precede dependents:\n{}",
        lifted.source
    );

    // Bound feature/constraint arguments emit bound expression and skip raw float emission.
    assert!(
        lifted
            .source
            .contains(".box_(\"base\", a_width, 20.0, 2.0, 2.0)"),
        "expected bound width in:\n{}",
        lifted.source
    );
    assert!(
        lifted.source.contains(".radius(1, c_arc_r);"),
        "expected bound radius constraint in:\n{}",
        lifted.source
    );

    // Single float literal parameter (`16.0`) has a valid literal link; bound fields do not.
    assert_literal_links_exact(&lifted);
    assert!(
        lifted.literal_links.iter().any(|l| l.json_key == "b_base"
            && l.literal == "16.0"
            && (l.value - 16.0).abs() < 1e-9),
        "expected literal link for b_base in {:?}",
        lifted.literal_links
    );
    assert!(
        !lifted
            .literal_links
            .iter()
            .any(|l| l.record_index == 0 && l.json_key == "width"),
        "bound record field must skip literal link emission"
    );
    assert!(
        !lifted
            .literal_links
            .iter()
            .any(|l| l.record_index == 2 && l.json_key == "value"),
        "bound radius constraint must skip literal link emission"
    );

    // Unbound `Radius` constraint still lifts with literal link.
    let mut unbound_doc = doc.clone();
    unbound_doc.parameters.clear();
    unbound_doc.bindings.clear();
    let unbound_lifted = lift_document(&unbound_doc);
    assert!(unbound_lifted.source.contains(".radius(1, 12.0);"));
    assert_literal_links_exact(&unbound_lifted);
    assert!(
        unbound_lifted
            .literal_links
            .iter()
            .any(|l| l.record_index == 2 && l.json_key == "value" && (l.value - 12.0).abs() < 1e-9)
    );

    // Generated Rust source parses cleanly via `syn`.
    let stmts = locate_statements(&lifted.source).expect("lifted parameterized source parses");
    assert!(
        stmts
            .iter()
            .any(|s| s.part == "plate" && s.feature == "base")
    );
    assert!(
        stmts
            .iter()
            .any(|s| s.part == "plate" && s.feature == "profile")
    );
}

#[test]
fn assembly_mate_lowers_solves_and_lifts_without_unlifted_records() {
    let base = Part::new("base").box_("body", 40.0, 40.0, 2.0, 2.0);
    let arm = Part::new("arm").box_("body", 20.0, 10.0, 1.0, 1.0);
    let slider = Part::new("slider").box_("body", 8.0, 8.0, 1.0, 1.0);
    let cap = Part::new("cap").box_("body", 6.0, 6.0, 1.0, 1.0);
    let tab = Part::new("tab").box_("body", 6.0, 6.0, 1.0, 1.0);
    let lug = Part::new("lug").box_("body", 6.0, 6.0, 1.0, 1.0);

    let asm = Assembly::new("rig")
        .place("base", Placement::at(mm(10.0), mm(0.0), mm(0.0)), 1)
        .expect("place base")
        .place("arm", Placement::origin(), 1)
        .expect("place arm")
        .place("slider", Placement::origin(), 1)
        .expect("place slider")
        .place("cap", Placement::origin(), 1)
        .expect("place cap")
        .place("tab", Placement::origin(), 1)
        .expect("place tab")
        .place("lug", Placement::origin(), 1)
        .expect("place lug")
        .mate(
            "m_rev",
            TopologyAnchor::new(
                "rig/base#1",
                [0.0, 0.0, 2.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "top",
            ),
            TopologyAnchor::new(
                "rig/arm#1",
                [0.0, 0.0, -1.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "bot",
            ),
            MateKind::Revolute { angle: 90.0 },
        )
        .expect("revolute mate")
        .mate(
            "m_slide",
            TopologyAnchor::new(
                "rig/arm#1",
                [5.0, 0.0, 1.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "rail",
            ),
            TopologyAnchor::new(
                "rig/slider#1",
                [0.0, 0.0, -1.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "shoe",
            ),
            MateKind::Slider { offset: 4.5 },
        )
        .expect("slider mate")
        .mate(
            "m_dist",
            TopologyAnchor::new(
                "rig/base#1",
                [5.0, 5.0, 2.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "deck",
            ),
            TopologyAnchor::new(
                "rig/cap#1",
                [0.0, 0.0, -1.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "base",
            ),
            MateKind::Distance { value: 3.25 },
        )
        .expect("distance mate")
        .mate(
            "m_ang",
            TopologyAnchor::new(
                "rig/base#1",
                [-5.0, 0.0, 2.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "side",
            ),
            TopologyAnchor::new(
                "rig/tab#1",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "face",
            ),
            MateKind::Angle { degrees: 30.0 },
        )
        .expect("angle mate")
        .mate(
            "m_fast",
            TopologyAnchor::new(
                "rig/base#1",
                [0.0, -5.0, 2.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "boss",
            ),
            TopologyAnchor::new(
                "rig/lug#1",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "seat",
            ),
            MateKind::Fastened {
                offset: [1.5, -2.5, 3.5],
                angles: [15.0, 0.0, 0.0],
            },
        )
        .expect("fastened mate");

    // `Assembly::lower()` and `Assembly::program()` emit `doc.mate` records with solved placements.
    let lowered = asm.lower().unwrap();
    assert_eq!(lowered.iter().filter(|r| r.command == MATE).count(), 5);
    assert!(lowered.iter().all(|r| r.at.is_some()));

    let asm_doc = asm.program(Unit::Millimetre).unwrap();
    let cap_occ_standalone = asm_doc
        .program
        .iter()
        .find(|r| r.id == "rig/cap#1")
        .expect("cap occurrence");
    assert!((cap_occ_standalone.params["x"].as_f64().unwrap() - 15.0).abs() < 1e-6);
    assert!((cap_occ_standalone.params["y"].as_f64().unwrap() - 5.0).abs() < 1e-6);
    assert!((cap_occ_standalone.params["z"].as_f64().unwrap() - 6.25).abs() < 1e-6);

    // `emit_with_assemblies` emits parts + solved occurrences + canonical `doc.mate` records.
    let manifest = Manifest::parse("[project]\nname = \"rig\"\nunits = \"mm\"\n").unwrap();
    let doc = emit_with_assemblies(&[base, arm, slider, cap, tab, lug], &[asm], &manifest).unwrap();

    let slider_occ = doc
        .program
        .iter()
        .find(|r| r.id == "rig/slider#1")
        .expect("slider occurrence");
    // arm is at (10, 0, 3) rotated 90 deg about Z, so arm local (5, 0, 1) -> (10, 5, 4);
    // slider offsets +4.5 along Z and has local child z = -1 -> z = 4 + 4.5 + 1 = 9.5.
    assert!((slider_occ.params["x"].as_f64().unwrap() - 10.0).abs() < 1e-6);
    assert!((slider_occ.params["y"].as_f64().unwrap() - 5.0).abs() < 1e-6);
    assert!((slider_occ.params["z"].as_f64().unwrap() - 9.5).abs() < 1e-6);

    let lifted = lift_document(&doc);
    assert!(
        lifted.is_complete(),
        "mated assembly must lift with 0 unlifted records: {:?}",
        lifted.unlifted
    );
    assert!(lifted.source.contains("MateKind::Revolute { angle: 90.0 }"));
    assert!(lifted.source.contains("MateKind::Slider { offset: 4.5 }"));
    assert!(lifted.source.contains("MateKind::Distance { value: 3.25 }"));
    assert!(lifted.source.contains("MateKind::Angle { degrees: 30.0 }"));
    assert!(
        lifted
            .source
            .contains("MateKind::Fastened { offset: [1.5, -2.5, 3.5], angles: [15.0, 0.0, 0.0] }")
    );
    assert_literal_links_exact(&lifted);

    let mate_indices: Vec<usize> = doc
        .program
        .iter()
        .enumerate()
        .filter(|(_, r)| r.command == MATE)
        .map(|(idx, _)| idx)
        .collect();
    assert_eq!(mate_indices.len(), 5);
    for &idx in &mate_indices {
        let link = lifted
            .line_links
            .iter()
            .find(|l| l.record_index == idx)
            .unwrap_or_else(|| panic!("missing LiftedLineLink for mate record {idx}"));
        let mp: MateParams = serde_json::from_value(doc.program[idx].params.clone()).unwrap();
        assert!(link.entity_ids.contains(&mp.parent.entity));
        assert!(link.entity_ids.contains(&mp.child.entity));
    }
    assert!(
        lifted
            .literal_links
            .iter()
            .any(|l| l.record_index == mate_indices[0]
                && l.json_key == "angle"
                && (l.value - 90.0).abs() < 1e-9)
    );
    assert!(
        lifted
            .literal_links
            .iter()
            .any(|l| l.record_index == mate_indices[1]
                && l.json_key == "offset"
                && (l.value - 4.5).abs() < 1e-9)
    );
    assert!(
        lifted
            .literal_links
            .iter()
            .any(|l| l.record_index == mate_indices[2]
                && l.json_key == "value"
                && (l.value - 3.25).abs() < 1e-9)
    );
    assert!(
        lifted
            .literal_links
            .iter()
            .any(|l| l.record_index == mate_indices[3]
                && l.json_key == "degrees"
                && (l.value - 30.0).abs() < 1e-9)
    );
    assert!(
        lifted
            .literal_links
            .iter()
            .any(|l| l.record_index == mate_indices[4]
                && l.json_key == "kind.offset[1]"
                && (l.value - (-2.5)).abs() < 1e-9)
    );
    assert!(
        lifted
            .literal_links
            .iter()
            .any(|l| l.record_index == mate_indices[4]
                && l.json_key == "kind.angles[0]"
                && (l.value - 15.0).abs() < 1e-9)
    );

    let stmts = locate_statements(&lifted.source).expect("lifted mated source parses cleanly");
    assert!(stmts.iter().any(|s| s.feature == "m_rev"));
    assert!(stmts.iter().any(|s| s.feature == "m_fast"));
}

#[test]
fn assembly_mate_refuses_invalid_anchors_non_finite_and_cycles() {
    let a = TopologyAnchor::new("a", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "top");
    let b = TopologyAnchor::new("b", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "bot");
    let c = TopologyAnchor::new("c", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "side");

    // Empty entity
    let bad_entity = TopologyAnchor::new("", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "x");
    assert!(
        Assembly::new("p")
            .mate("m1", bad_entity, b.clone(), MateKind::Coincident)
            .is_err()
    );

    // Zero normal
    let zero_norm = TopologyAnchor::new("a", [0.0; 3], [0.0; 3], [1.0, 0.0, 0.0], "x");
    assert!(
        Assembly::new("p")
            .mate("m1", zero_norm, b.clone(), MateKind::Coincident)
            .is_err()
    );

    // Non-finite scalar
    assert!(
        Assembly::new("p")
            .mate(
                "m1",
                a.clone(),
                b.clone(),
                MateKind::Distance { value: f64::NAN }
            )
            .is_err()
    );

    // Self-loop
    assert!(
        Assembly::new("p")
            .mate("m1", a.clone(), a.clone(), MateKind::Coincident)
            .is_err()
    );

    // Multi-hop cycle A -> B -> C -> A
    let err = Assembly::new("p")
        .mate("m1", a.clone(), b.clone(), MateKind::Coincident)
        .unwrap()
        .mate("m2", b.clone(), c.clone(), MateKind::Coincident)
        .unwrap()
        .mate("m3", c.clone(), a.clone(), MateKind::Coincident)
        .expect_err("cycle must be refused");
    assert!(err.contains("cycle"), "got {err}");

    // Duplicate mate id
    let err_dup = Assembly::new("p")
        .mate("m1", a.clone(), b.clone(), MateKind::Coincident)
        .unwrap()
        .mate("m1", b, c, MateKind::Parallel)
        .expect_err("duplicate mate id must be refused");
    assert!(err_dup.contains("duplicate"), "got {err_dup}");
}

#[test]
fn lifts_bound_mate_parameter_into_assembly_let_decl() {
    let mut doc = Document::new(
        DocumentId::new("bound-mate").expect("id"),
        "Bound Mate",
        Unit::Millimetre,
    );
    doc.parameters
        .insert("clearance".to_owned(), "4.5".to_owned());
    doc.bindings
        .insert("asm/mate#0.kind.value".to_owned(), "clearance".to_owned());
    doc.push(Record::new(
        "asm/base#1",
        OCCURRENCE,
        serde_json::to_value(OccurrenceParams {
            assembly_path: Vec::new(),
            definition: "base".to_owned(),
            x: 0.0,
            y: 0.0,
            z: 0.0,
            spin: 0.0,
            tilt: 0.0,
            roll: 0.0,
            quantity: 1,
            unit: None,
            grounded: false,
            flexible: false,
        })
        .unwrap(),
    ));
    doc.push(Record::new(
        "asm/lid#1",
        OCCURRENCE,
        serde_json::to_value(OccurrenceParams {
            assembly_path: Vec::new(),
            definition: "lid".to_owned(),
            x: 0.0,
            y: 0.0,
            z: 4.5,
            spin: 0.0,
            tilt: 0.0,
            roll: 0.0,
            quantity: 1,
            unit: None,
            grounded: false,
            flexible: false,
        })
        .unwrap(),
    ));
    doc.push(Record::new(
        "asm/mate#0",
        MATE,
        serde_json::to_value(MateParams {
            id: "gap".to_owned(),
            parent: TopologyAnchor::new(
                "asm/base#1",
                [0.0; 3],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "top",
            ),
            child: TopologyAnchor::new(
                "asm/lid#1",
                [0.0; 3],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "bot",
            ),
            kind: MateKind::Distance { value: 4.5 },
        })
        .unwrap(),
    ));

    let lifted = lift_document(&doc);
    assert!(lifted.is_complete(), "unlifted: {:?}", lifted.unlifted);
    assert!(lifted.source.contains("let clearance: f64 = 4.5;"));
    assert!(
        lifted
            .source
            .contains("MateKind::Distance { value: clearance }")
    );
    assert_literal_links_exact(&lifted);
}

#[test]
fn an_ambiguous_local_assembly_definition_is_not_guessed() {
    let mut doc = Document::new(DocumentId::new("mount").unwrap(), "Mount", Unit::Millimetre);
    for part in ["left", "right"] {
        let mut record = Record::new(
            format!("{part}/h1"),
            CREATE_BODY,
            json!({"width":20,"height":10,"below":5,"above":5}),
        );
        record.resolved.insert("created".into(), vec!["f1".into()]);
        doc.push(record);
    }
    doc.push(Record::new("h3", OCCURRENCE, json!({"definition":"f1"})));
    let lifted = lift_document(&doc);
    assert_eq!(lifted.unlifted.len(), 1);
    assert!(
        lifted.unlifted[0].reason.contains("more than one part"),
        "{:?}",
        lifted.unlifted
    );
}

#[test]
fn a_part_cannot_build_a_projection_from_another_parts_private_history() {
    let mut doc = Document::new(DocumentId::new("mount").unwrap(), "Mount", Unit::Millimetre);
    for id in ["plate/base", "rib/base"] {
        doc.push(Record::new(
            id,
            CREATE_BODY,
            json!({"width":20,"height":8,"below":1,"above":1}),
        ));
    }
    doc.push(Record::new(
        "rib/section",
        CREATE_PROFILE,
        json!({
            "points":[[-10,-4],[10,-4],[0,4]],"above":1,"below":1,
            "projections":[{"entity":"plate/base","edge":10,"vertices":[0,1]}]
        }),
    ));
    let lifted = lift_document(&doc);
    assert!(!lifted.is_complete(), "{}", lifted.source);
    assert_eq!(lifted.unlifted.len(), 1);
    assert_eq!(lifted.unlifted[0].record_id, "rib/section");
    assert!(lifted.unlifted[0].reason.contains("plate/base"));
    assert!(!lifted.source.contains(".closed_loop("));
}
