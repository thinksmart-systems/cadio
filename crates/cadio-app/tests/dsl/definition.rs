use cadio_app::session::driver::Driver;
#[path = "../support/bore.rs"]
mod bore;
use serde_json::json;

#[test]
fn a_lifted_occurrence_still_places_the_selected_definition() {
    let mut d = bore::cut_stock(3.);
    let wall = bore::bore_at(&d, "f3", 3.);
    for (id, params) in [
        ("doc.occurrence", json!({"definition":"f3","x":80})),
        (
            "doc.offset_faces",
            json!({"id":"f3","faces":[wall],"distance":0.5}),
        ),
        (
            "doc.create_body",
            json!({"width":25,"height":12,"below":3,"above":4}),
        ),
    ] {
        d.call(id, params).unwrap();
    }
    for _ in 0..2 {
        let lifted = d.call("observe.rust_dsl", json!({})).unwrap().result;
        assert_eq!(lifted["complete"], true);
        d.call("doc.apply_rust_dsl", json!({"source":lifted["source"]}))
            .unwrap();
        let occurrence = d
            .session()
            .program()
            .iter()
            .find(|r| r.command == "doc.occurrence")
            .unwrap();
        assert_eq!(occurrence.params["definition"], "document/f3");
        assert_eq!(occurrence.params["x"], 80.);
        let volume = d
            .session()
            .document_feature(&occurrence.id)
            .unwrap()
            .volume()
            .unwrap();
        assert!(
            (volume - (2000. - 22.5 * std::f64::consts::PI)).abs() < 1e-6,
            "{volume}"
        );
    }
}

#[test]
fn placing_an_edited_part_references_the_body_instead_of_the_edit() {
    let mut d = Driver::new();
    let source = r#"
        use cadio_design::{Assembly, Part, Placement};
        pub fn plate() -> Part {
            Part::new("plate")
                .box_("base", 20.0, 10.0, 5.0, 5.0)
                .fillet("round", "base", 1.0)
        }
        pub fn product() -> Result<Assembly, String> {
            let mut assembly = Assembly::new("product");
            assembly = assembly.place("plate", Placement::origin(), 1)?;
            Ok(assembly)
        }
    "#;
    d.call("doc.apply_rust_dsl", json!({"source":source}))
        .unwrap();
    let occurrence = d.session().program().last().unwrap();
    assert_eq!(occurrence.params["definition"], "plate/base");
    assert_eq!(
        d.session()
            .document_feature(&occurrence.id)
            .unwrap()
            .body
            .as_ref()
            .unwrap()
            .face_count(),
        10
    );
}

#[test]
fn a_mirror_creates_the_placed_body_and_a_datum_leaves_it_alone() {
    for suffix in ["", r#".datum_plane("reference", "xy", 3.0)"#] {
        let mut d = Driver::new();
        let source = r#"
            use cadio_design::{Assembly, Part, Placement};
            pub fn plate() -> Part {
                Part::new("plate")
                    .box_("base", 20.0, 10.0, 2.0, 8.0)
                    .mirror_on("copy", "base", "xy")SUFFIX
            }
            pub fn product() -> Result<Assembly, String> {
                let mut assembly = Assembly::new("product");
                assembly = assembly.place("plate", Placement::origin(), 1)?;
                Ok(assembly)
            }
        "#
        .replace("SUFFIX", suffix);
        d.call("doc.apply_rust_dsl", json!({"source":source}))
            .unwrap();
        let occurrence = d.session().program().last().unwrap();
        assert_eq!(occurrence.params["definition"], "plate/copy");
        let body = d.session().document_feature(&occurrence.id).unwrap();
        let (centre, _) = body.moments().unwrap();
        assert!((centre[2] + 3.).abs() < 1e-6, "{centre:?}");
    }
}

#[test]
fn rust_dsl_material_assignments_round_trip_and_cli_eval_pipeline_works() {
    let source = r#"
        use cadio_design::Part;
        pub fn housing() -> Part {
            Part::new("housing")
                .box_("base", 30.0, 20.0, 4.0, 4.0)
                .material("base", "carbon_fiber")
                .material("asm/bolt#1", "rubber_grip")
        }
    "#;
    let evaluated = cadio_design::eval_rust_dsl(source).expect("eval Rust DSL with material");
    assert_eq!(
        evaluated
            .document
            .entity_materials
            .get("housing/base")
            .map(String::as_str),
        Some("carbon_fiber")
    );
    assert_eq!(
        evaluated
            .document
            .entity_materials
            .get("asm/bolt#1")
            .map(String::as_str),
        Some("rubber_grip")
    );
    let text = evaluated.document.to_text();
    assert!(text.contains("! material housing/base carbon_fiber\n"));
    assert!(text.contains("! material asm/bolt#1 rubber_grip\n"));
    let parsed = cadio_model::Document::parse(&text).expect("parse serialized .cadio");
    let lifted = cadio_design::lift_document(&parsed);
    assert!(
        lifted
            .source
            .contains(".material(\"base\", \"carbon_fiber\")"),
        "lifted source must retain .material():\n{}",
        lifted.source
    );
    assert!(
        lifted
            .source
            .contains(".material(\"asm/bolt#1\", \"rubber_grip\")"),
        "lifted source must retain assembly occurrence material:\n{}",
        lifted.source
    );
    let re_eval = cadio_design::eval_rust_dsl(&lifted.source).expect("re-eval lifted source");
    assert_eq!(
        re_eval.document.entity_materials,
        evaluated.document.entity_materials
    );

    // Removing a DSL-owned `.material(...)` on re-evaluation clears the obsolete assignment.
    let mut d = Driver::new();
    d.call("doc.apply_rust_dsl", json!({ "source": source }))
        .unwrap();
    assert_eq!(
        d.session()
            .entity_materials()
            .get("housing/base")
            .map(String::as_str),
        Some("carbon_fiber")
    );
    let source_without_material = r#"
        use cadio_design::Part;
        pub fn housing() -> Part {
            Part::new("housing")
                .box_("base", 30.0, 20.0, 4.0, 4.0)
        }
    "#;
    d.call(
        "doc.apply_rust_dsl",
        json!({ "source": source_without_material }),
    )
    .unwrap();
    assert!(
        !d.session().entity_materials().contains_key("housing/base"),
        "removing DSL-owned .material() must clear it on re-evaluation"
    );

    // End-to-end `cadio eval` CLI pipeline: Rust DSL -> .cadio + .step + PNG + JSON report.
    let tmp = std::env::temp_dir().join(format!("cadio-eval-cli-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let dsl_path = tmp.join("housing.rs");
    let cadio_out = tmp.join("housing.cadio");
    let step_out = tmp.join("housing.step");
    let png_out = tmp.join("iso.png");
    let sec_out = tmp.join("section.png");
    let report_out = tmp.join("report.json");
    std::fs::write(&dsl_path, source).unwrap();

    let exit = cadio_app::eval_cli::run(vec![
        dsl_path.display().to_string(),
        "--save".to_owned(),
        cadio_out.display().to_string(),
        "--export-step".to_owned(),
        step_out.display().to_string(),
        "--render".to_owned(),
        png_out.display().to_string(),
        "--section".to_owned(),
        format!("z=0:{}", sec_out.display()),
        "--width".to_owned(),
        "320".to_owned(),
        "--height".to_owned(),
        "240".to_owned(),
        "--report-json".to_owned(),
        report_out.display().to_string(),
    ]);
    assert_eq!(exit, std::process::ExitCode::SUCCESS);
    assert!(
        std::fs::read_to_string(&cadio_out)
            .unwrap()
            .contains("! material housing/base carbon_fiber")
    );
    assert!(
        std::fs::read_to_string(&step_out)
            .unwrap()
            .contains("ISO-10303-21;")
    );
    assert!(std::fs::metadata(&png_out).unwrap().len() > 500);
    assert!(std::fs::metadata(&sec_out).unwrap().len() > 500);
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&report_out).unwrap()).unwrap();
    assert_eq!(report["bodies"], json!(1));

    // Relative output paths must resolve against cwd so Host path policy accepts them.
    let rel_name = format!("target/cadio-eval-rel-test-{}.cadio", std::process::id());
    let rel_exit = cadio_app::eval_cli::run(vec![
        dsl_path.display().to_string(),
        "--save".to_owned(),
        rel_name.clone(),
        "--report-json".to_owned(),
        report_out.display().to_string(),
    ]);
    assert_eq!(rel_exit, std::process::ExitCode::SUCCESS);
    assert!(
        std::fs::read_to_string(&rel_name)
            .unwrap()
            .contains("! material housing/base carbon_fiber")
    );
    let _ = std::fs::remove_file(&rel_name);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn part_program_and_lifted_occurrence_materials_preserve_identities() {
    use cadio_design::{Part, lift_document};
    use cadio_model::{Document, DocumentId, Record, Unit};

    // Single-part builders (`Part::program` / `Part::text`) must carry `.material(...)`.
    let part = Part::new("housing")
        .box_("base", 30.0, 20.0, 4.0, 4.0)
        .material("base", "brushed_titanium");
    let single_doc = part.program(Unit::Millimetre);
    assert_eq!(
        single_doc
            .entity_materials
            .get("housing/base")
            .map(String::as_str),
        Some("brushed_titanium")
    );
    assert!(
        part.text(Unit::Millimetre)
            .contains("! material housing/base brushed_titanium")
    );

    // Lifting an occurrence moved into the flat assembly must remap its material target.
    let mut doc = Document::new(DocumentId::new("asm").unwrap(), "asm", Unit::Millimetre);
    doc.push(Record::new(
        "housing/base",
        "doc.create_body",
        json!({
            "kind": "box",
            "x": 10.0,
            "y": 10.0,
            "z": 10.0,
            "origin": [0.0, 0.0, 0.0]
        }),
    ));
    let mut occ = Record::new(
        "housing/copy",
        "doc.occurrence",
        json!({
            "definition": "housing/base",
            "x": 25.0,
            "y": 0.0,
            "z": 0.0,
            "quantity": 1
        }),
    );
    occ.resolved
        .insert("created".to_owned(), vec!["housing/copy".to_owned()]);
    doc.push(occ);
    doc.entity_materials
        .insert("housing/copy".to_owned(), "anodized_cobalt".to_owned());

    let lifted = lift_document(&doc);
    assert!(
        lifted
            .source
            .contains(r#".material("assembly/housing/base#1", "anodized_cobalt")"#),
        "expected lifted occurrence material to remap to assembly/housing/base#1, got:\n{}",
        lifted.source
    );
    let re_eval = cadio_design::eval_rust_dsl(&lifted.source).unwrap();
    assert_eq!(
        re_eval
            .document
            .entity_materials
            .get("assembly/housing/base#1")
            .map(String::as_str),
        Some("anodized_cobalt")
    );
}

#[test]
fn cadio_eval_animate_param_renders_distinct_motion_frames_and_rejects_unknown_param() {
    let source = r#"
        use cadio_design::Part;
        pub fn slider() -> Part {
            let stroke = 10.0;
            Part::new("slider")
                .box_("block", stroke, 12.0, 4.0, 4.0)
                .material("block", "brushed_titanium")
        }
    "#;
    let tmp = std::env::temp_dir().join(format!("cadio-eval-anim-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let dsl_path = tmp.join("slider.rs");
    let frames_dir = tmp.join("frames");
    let report_out = tmp.join("report.json");
    std::fs::write(&dsl_path, source).unwrap();

    let exit = cadio_app::eval_cli::run(vec![
        dsl_path.display().to_string(),
        "--animate-param".to_owned(),
        format!("stroke=10..30:3:{}", frames_dir.display()),
        "--width".to_owned(),
        "240".to_owned(),
        "--height".to_owned(),
        "180".to_owned(),
        "--report-json".to_owned(),
        report_out.display().to_string(),
    ]);
    assert_eq!(exit, std::process::ExitCode::SUCCESS);
    let f0 = std::fs::read(frames_dir.join("frame_000.png")).unwrap();
    let f1 = std::fs::read(frames_dir.join("frame_001.png")).unwrap();
    let f2 = std::fs::read(frames_dir.join("frame_002.png")).unwrap();
    assert!(f0.len() > 500 && f1.len() > 500 && f2.len() > 500);
    assert_ne!(f0, f2, "animated sweep must produce distinct frame pixels");

    // Unknown parameter must fail loudly instead of silently rendering static frames.
    let bad_exit = cadio_app::eval_cli::run(vec![
        dsl_path.display().to_string(),
        "--animate-param".to_owned(),
        format!("nonexistent=0..10:2:{}", frames_dir.display()),
        "--width".to_owned(),
        "160".to_owned(),
        "--height".to_owned(),
        "120".to_owned(),
    ]);
    assert_ne!(bad_exit, std::process::ExitCode::SUCCESS);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn assembly_occurrences_inherit_part_materials_while_explicit_overrides_win() {
    let source = r#"
        use cadio_design::{Assembly, Part, Placement, mm};
        pub fn crankcase() -> Part {
            Part::new("crankcase")
                .box_("block", 40.0, 30.0, 10.0, 10.0)
                .fillet("rounded", "block", 1.5)
                .material("block", "brushed_aluminum")
        }
        pub fn cylinder() -> Part {
            Part::new("cylinder")
                .box_("body", 16.0, 16.0, 12.0, 12.0)
                .fillet("rounded", "body", 1.0)
                .material("rounded", "anodized_cobalt")
                .material("v_twin_engine/cylinder#2", "carbon_fiber")
        }
        pub fn v_twin_engine() -> Result<Assembly, String> {
            let mut assembly = Assembly::new("v_twin_engine");
            assembly = assembly.place("crankcase", Placement::origin(), 1)?;
            assembly = assembly.place("cylinder", Placement::at(mm(60.0), mm(0.0), mm(0.0)), 1)?;
            assembly = assembly.place("cylinder", Placement::at(mm(-60.0), mm(0.0), mm(0.0)), 1)?;
            Ok(assembly)
        }
    "#;
    let evaluated = cadio_design::eval_rust_dsl(source).expect("eval assembly with materials");
    assert_eq!(
        evaluated
            .document
            .entity_materials
            .get("v_twin_engine/crankcase#1")
            .map(String::as_str),
        Some("brushed_aluminum"),
        "occurrence must inherit material from resolved part body"
    );
    assert_eq!(
        evaluated
            .document
            .entity_materials
            .get("v_twin_engine/cylinder#1")
            .map(String::as_str),
        Some("anodized_cobalt"),
        "occurrence must inherit material from part's final feature"
    );
    assert_eq!(
        evaluated
            .document
            .entity_materials
            .get("v_twin_engine/cylinder#2")
            .map(String::as_str),
        Some("carbon_fiber"),
        "explicit per-occurrence material override must win over inherited part material"
    );

    let mut d = Driver::new();
    d.call("doc.apply_rust_dsl", json!({ "source": source }))
        .unwrap();
    assert_eq!(
        d.session()
            .entity_materials()
            .get("v_twin_engine/crankcase#1")
            .map(String::as_str),
        Some("brushed_aluminum")
    );
    assert_eq!(
        d.session()
            .entity_materials()
            .get("v_twin_engine/cylinder#1")
            .map(String::as_str),
        Some("anodized_cobalt")
    );
    assert_eq!(
        d.session()
            .entity_materials()
            .get("v_twin_engine/cylinder#2")
            .map(String::as_str),
        Some("carbon_fiber")
    );

    // An explicit session-level `view.material` override on an occurrence must survive an
    // unrelated Rust source edit instead of being overwritten by the unchanged inherited default.
    d.call(
        "view.material",
        json!({
            "entity": "v_twin_engine/crankcase#1",
            "material": "rubber_grip"
        }),
    )
    .unwrap();
    let edited_source = source.replace("40.0, 30.0", "42.0, 30.0");
    d.call("doc.apply_rust_dsl", json!({ "source": edited_source }))
        .unwrap();
    assert_eq!(
        d.session()
            .entity_materials()
            .get("v_twin_engine/crankcase#1")
            .map(String::as_str),
        Some("rubber_grip"),
        "session-level occurrence override must survive unrelated Rust edits"
    );
}

#[test]
fn cadio_eval_reports_assembly_interferences_and_enforces_strict_mode() {
    let colliding_source = r#"
        use cadio_design::{Assembly, Part, Placement, mm};
        pub fn block_a() -> Part {
            Part::new("block_a").box_("body", 20.0, 20.0, 10.0, 10.0)
        }
        pub fn block_b() -> Part {
            Part::new("block_b").box_("body", 20.0, 20.0, 10.0, 10.0)
        }
        pub fn clash_asm() -> Result<Assembly, String> {
            let mut assembly = Assembly::new("clash_asm");
            assembly = assembly.place("block_a", Placement::origin(), 1)?;
            assembly = assembly.place("block_b", Placement::at(mm(5.0), mm(0.0), mm(0.0)), 1)?;
            Ok(assembly)
        }
    "#;
    let clear_source = r#"
        use cadio_design::{Assembly, Part, Placement, mm};
        pub fn block_a() -> Part {
            Part::new("block_a").box_("body", 20.0, 20.0, 10.0, 10.0)
        }
        pub fn block_b() -> Part {
            Part::new("block_b").box_("body", 20.0, 20.0, 10.0, 10.0)
        }
        pub fn clear_asm() -> Result<Assembly, String> {
            let mut assembly = Assembly::new("clear_asm");
            assembly = assembly.place("block_a", Placement::origin(), 1)?;
            assembly = assembly.place("block_b", Placement::at(mm(40.0), mm(0.0), mm(0.0)), 1)?;
            Ok(assembly)
        }
    "#;

    let tmp = std::env::temp_dir().join(format!(
        "cadio-eval-interference-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let clash_path = tmp.join("clash.rs");
    let clear_path = tmp.join("clear.rs");
    let clash_report_path = tmp.join("clash_report.json");
    let strict_report_path = tmp.join("strict_report.json");
    let clear_report_path = tmp.join("clear_report.json");
    std::fs::write(&clash_path, colliding_source).unwrap();
    std::fs::write(&clear_path, clear_source).unwrap();

    // Non-strict mode reports the collision in JSON and exits 0.
    let exit_warn = cadio_app::eval_cli::run(vec![
        clash_path.display().to_string(),
        "--report-json".to_owned(),
        clash_report_path.display().to_string(),
    ]);
    assert_eq!(exit_warn, std::process::ExitCode::SUCCESS);
    let clash_report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&clash_report_path).unwrap()).unwrap();
    assert_eq!(clash_report["interference_count"], json!(1));
    let pairs = clash_report["interferences"].as_array().unwrap();
    assert_eq!(pairs.len(), 1);
    assert!(
        pairs[0]["overlap_volume"].as_f64().unwrap_or(0.0) > 0.0,
        "expected positive overlap volume, got {pairs:?}"
    );

    // Strict mode fails with non-zero exit when interference_count > 0.
    let exit_strict_fail = cadio_app::eval_cli::run(vec![
        clash_path.display().to_string(),
        "--strict-interference".to_owned(),
        "--report-json".to_owned(),
        strict_report_path.display().to_string(),
    ]);
    assert_ne!(exit_strict_fail, std::process::ExitCode::SUCCESS);
    let strict_report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&strict_report_path).unwrap()).unwrap();
    assert_eq!(strict_report["interference_count"], json!(1));

    // Non-colliding assembly passes under --strict-interference with interference_count == 0,
    // and --render-mode rt --spp <N> produces a valid PNG (using RT or graceful fallback).
    let rt_png_path = tmp.join("clear_rt.png");
    let exit_clear = cadio_app::eval_cli::run(vec![
        clear_path.display().to_string(),
        "--strict-interference".to_owned(),
        "--render".to_owned(),
        rt_png_path.display().to_string(),
        "--render-mode".to_owned(),
        "rt".to_owned(),
        "--spp".to_owned(),
        "8".to_owned(),
        "--width".to_owned(),
        "200".to_owned(),
        "--height".to_owned(),
        "150".to_owned(),
        "--report-json".to_owned(),
        clear_report_path.display().to_string(),
    ]);
    assert_eq!(exit_clear, std::process::ExitCode::SUCCESS);
    assert!(std::fs::metadata(&rt_png_path).unwrap().len() > 500);
    let clear_report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&clear_report_path).unwrap()).unwrap();
    assert_eq!(clear_report["interference_count"], json!(0));
    assert_eq!(clear_report["interferences"], json!([]));

    // Invalid --render-mode and --spp values are rejected.
    let bad_mode = cadio_app::eval_cli::run(vec![
        clear_path.display().to_string(),
        "--render-mode".to_owned(),
        "bogus".to_owned(),
    ]);
    assert_ne!(bad_mode, std::process::ExitCode::SUCCESS);
    let bad_spp = cadio_app::eval_cli::run(vec![
        clear_path.display().to_string(),
        "--spp".to_owned(),
        "0".to_owned(),
    ]);
    assert_ne!(bad_spp, std::process::ExitCode::SUCCESS);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn eval_cli_strict_connectivity_passes_touching_or_mated_and_fails_floating() {
    let tmp = std::env::temp_dir().join(format!(
        "cadio_eval_connectivity_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp).unwrap();

    // 1. Touching + mated assembly: base touches collar, cap is linked to base by a clearance fit.
    let connected_source = r#"
use cadio_design::{Assembly, Part, Placement, mm};

pub fn block() -> Part {
    Part::new("block").box_("b", 10.0, 10.0, 5.0, 5.0)
}

pub fn product() -> Result<Assembly, String> {
    let mut asm = Assembly::new("connected_asm");
    asm = asm.place("block", Placement::at(mm(0.0), mm(0.0), mm(0.0)), 1)?;
    asm = asm.place("block", Placement::at(mm(10.0), mm(0.0), mm(0.0)), 1)?;
    asm = asm.place("block", Placement::at(mm(-10.1), mm(0.0), mm(0.0)), 1)?;
    asm = asm.fit("connected_asm/block#1", "connected_asm/block#3", mm(0.1), mm(0.01))?;
    Ok(asm)
}
"#;

    // 2. Assembly with a floating detached body.
    let floating_source = r#"
use cadio_design::{Assembly, Part, Placement, mm};

pub fn block() -> Part {
    Part::new("block").box_("b", 10.0, 10.0, 5.0, 5.0)
}

pub fn floater() -> Part {
    Part::new("floater").box_("f", 6.0, 6.0, 3.0, 3.0)
}

pub fn product() -> Result<Assembly, String> {
    let mut asm = Assembly::new("floating_asm");
    asm = asm.place("block", Placement::at(mm(0.0), mm(0.0), mm(0.0)), 1)?;
    asm = asm.place("block", Placement::at(mm(10.0), mm(0.0), mm(0.0)), 1)?;
    asm = asm.place("floater", Placement::at(mm(80.0), mm(0.0), mm(0.0)), 1)?;
    Ok(asm)
}
"#;

    let connected_path = tmp.join("connected.rs");
    let floating_path = tmp.join("floating.rs");
    let connected_report = tmp.join("connected_report.json");
    let floating_report = tmp.join("floating_report.json");
    let default_report = tmp.join("default_report.json");
    std::fs::write(&connected_path, connected_source).unwrap();
    std::fs::write(&floating_path, floating_source).unwrap();

    // Without --strict-connectivity, floating assembly still exits 0 (and omits connectivity fields).
    let exit_default = cadio_app::eval_cli::run(vec![
        floating_path.display().to_string(),
        "--report-json".to_owned(),
        default_report.display().to_string(),
    ]);
    assert_eq!(exit_default, std::process::ExitCode::SUCCESS);
    let default_json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&default_report).unwrap()).unwrap();
    assert!(default_json.get("component_count").is_none());

    // Properly touching + fitted assembly passes --strict-connectivity.
    let exit_connected = cadio_app::eval_cli::run(vec![
        connected_path.display().to_string(),
        "--strict-interference".to_owned(),
        "--strict-connectivity".to_owned(),
        "--report-json".to_owned(),
        connected_report.display().to_string(),
    ]);
    assert_eq!(exit_connected, std::process::ExitCode::SUCCESS);
    let conn_json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&connected_report).unwrap()).unwrap();
    assert_eq!(conn_json["component_count"], json!(1));
    assert_eq!(conn_json["floating_count"], json!(0));
    assert_eq!(conn_json["touching_body_count"], json!(2));

    // Assembly with a floating body fails --strict-connectivity and names the floating body.
    let exit_floating = cadio_app::eval_cli::run(vec![
        floating_path.display().to_string(),
        "--strict-connectivity".to_owned(),
        "--report-json".to_owned(),
        floating_report.display().to_string(),
    ]);
    assert_ne!(exit_floating, std::process::ExitCode::SUCCESS);
    let float_json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&floating_report).unwrap()).unwrap();
    assert_eq!(float_json["component_count"], json!(2));
    assert_eq!(float_json["floating_count"], json!(1));
    assert_eq!(float_json["touching_body_count"], json!(2));
    assert_eq!(
        float_json["floating_bodies"],
        json!(["floating_asm/floater#1"])
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn eval_cli_strict_connectivity_catches_gapped_mate_and_floating_arc() {
    let tmp = std::env::temp_dir().join(format!(
        "cadio_eval_gapped_mate_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp).unwrap();

    // Base and link_rod are kinematically mated with a 0.4 mm physical air gap (no declared fit),
    // plus a floating swept arc detached in mid-air.
    let source = r#"
use cadio_design::{Assembly, MateKind, Part, Placement, Profile, SweepCurve, TopologyAnchor, mm};

pub fn bushing() -> Part {
    Part::new("bushing").box_("b", 10.0, 10.0, 5.0, 5.0)
}

pub fn link_rod() -> Part {
    Part::new("link_rod").box_("r", 10.0, 10.0, 5.0, 5.0)
}

pub fn floating_arc() -> Part {
    Part::new("floating_arc").sweep(
        "arc",
        Profile::circle(mm(2.0)),
        SweepCurve::Circle {
            centre: [0.0, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
            radius: 30.0,
            start: 0.0,
            span: 0.5,
        },
    )
}

pub fn product() -> Result<Assembly, String> {
    Assembly::new("gapped_asm")
        .place("bushing", Placement::origin(), 1)?
        .place("link_rod", Placement::at(mm(10.4), mm(0.0), mm(0.0)), 1)?
        .place("floating_arc", Placement::at(mm(0.0), mm(0.0), mm(60.0)), 1)?
        .mate(
            "rod_pin",
            TopologyAnchor::new("gapped_asm/bushing#1", [5.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], "face"),
            TopologyAnchor::new("gapped_asm/link_rod#1", [-5.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], "face"),
            MateKind::Fastened {
                offset: [0.0, 0.0, 0.4],
                angles: [0.0, 0.0, 0.0],
            },
        )
}
"#;

    let src_path = tmp.join("gapped_mate.rs");
    let report_path = tmp.join("gapped_mate_report.json");
    std::fs::write(&src_path, source).unwrap();

    let exit = cadio_app::eval_cli::run(vec![
        src_path.display().to_string(),
        "--strict-connectivity".to_owned(),
        "--report-json".to_owned(),
        report_path.display().to_string(),
    ]);
    assert_ne!(exit, std::process::ExitCode::SUCCESS);

    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&report_path).unwrap()).unwrap();
    assert_eq!(report["component_count"], json!(3));
    assert_eq!(report["floating_count"], json!(3));
    assert_eq!(report["mated_with_air_gap_count"], json!(1));
    assert_eq!(
        report["mated_with_air_gap"],
        json!([["gapped_asm/bushing#1", "gapped_asm/link_rod#1"]])
    );
    let floating = report["floating_bodies"]
        .as_array()
        .expect("floating_bodies");
    assert!(
        floating.iter().any(|v| v == "gapped_asm/floating_arc#1"),
        "expected floating_arc to be reported: {report}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
