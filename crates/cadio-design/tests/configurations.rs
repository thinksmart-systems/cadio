//! Multi-SKU `[configurations.<name>]` manifest parsing, override evaluation, and all-or-nothing export.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::collections::BTreeMap;
use std::path::PathBuf;

use cadio_design::{
    ExportFormat, Manifest, Outcome, Rule, eval_rust_dsl_with_overrides, evaluate_configurations,
    export_configurations, mm,
};

fn scratch_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-configs-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

const MULTI_SKU_SOURCE: &str = r#"
use cadio_design::{Assembly, Part, Placement, Rule, mm};

const BASE_DEPTH: f64 = 10.0;

pub fn bracket() -> Part {
    let width = 30.0;
    let wall = 2.0;
    Part::new("bracket")
        .param("flange_h", "20.0")
        .box_("body", width, BASE_DEPTH, wall * 0.5, wall * 0.5)
        .bind("body.height", "flange_h")
        .rule(Rule::Mass {
            max_grams: 10.0,
            density: Some(0.0027),
        })
}

pub fn product() -> Result<Assembly, String> {
    let mut assembly = Assembly::new("product");
    assembly = assembly.pattern_linear(
        "bracket",
        Placement::origin(),
        [1.0, 0.0, 0.0],
        3,
        40.0,
        2,
    )?;
    Ok(assembly)
}
"#;

#[test]
fn parses_configurations_and_preserves_backwards_compatibility() {
    let legacy = "[project]\nname = \"legacy\"\nunits = \"mm\"\n";
    let legacy_manifest = Manifest::parse(legacy).expect("legacy manifest parses");
    assert!(legacy_manifest.configurations.is_empty());

    let toml = r#"
[project]
name = "multi"
units = "mm"

[check]
tolerance = "1e-6"
fail_on = ["rule_fail", "unallowed_refusal"]

[export]
dir = "out"
formats = ["stl", "step"]

[configurations.small]
meta.description = "Compact SKU"
width = 20.0
wall = 2.0

[configurations.large-rev1]
meta.description = "Heavy duty SKU"
width = "50.0"
wall = 4.0
flange_h = 30.0
"#;
    let manifest = Manifest::parse(toml).expect("multi-SKU manifest parses");
    assert_eq!(manifest.configurations.len(), 2);

    let small = &manifest.configurations["small"];
    assert_eq!(small.description.as_deref(), Some("Compact SKU"));
    assert_eq!(small.parameters["width"], 20.0);
    assert_eq!(small.parameters["wall"], 2.0);

    let large = &manifest.configurations["large-rev1"];
    assert_eq!(large.description.as_deref(), Some("Heavy duty SKU"));
    assert_eq!(large.parameters["width"], 50.0);
    assert_eq!(large.parameters["wall"], 4.0);
    assert_eq!(large.parameters["flange_h"], 30.0);
}

#[test]
fn refuses_invalid_configuration_names_identifiers_duplicates_and_non_finite() {
    let base = "[project]\nunits = \"mm\"\n";

    let bare_section = format!("{base}[configurations]\n");
    let err = Manifest::parse(&bare_section).expect_err("bare [configurations] rejected");
    assert_eq!(err.line, 3);

    let bad_name = format!("{base}[configurations.bad.sku]\n");
    let err = Manifest::parse(&bad_name).expect_err("dotted SKU name rejected");
    assert_eq!(err.line, 3);

    for invalid in ["\".\"", "\"..\"", "\"outside/dir\""] {
        assert!(Manifest::parse(&format!("{base}[configurations.{invalid}]\n")).is_err());
    }
    assert!(
        Manifest::parse(&format!(
            "{base}[design]\nactive_configuration = \"absent\"\n"
        ))
        .is_err()
    );

    let dup_config =
        format!("{base}[configurations.sku1]\nw = 10\n[configurations.sku1]\nw = 20\n");
    let err = Manifest::parse(&dup_config).expect_err("duplicate config rejected");
    assert_eq!(err.line, 5);
    assert!(err.reason.contains("duplicate configuration"), "{err}");

    let bad_param = format!("{base}[configurations.sku1]\nbad-param = 10\n");
    let err = Manifest::parse(&bad_param).expect_err("invalid identifier rejected");
    assert_eq!(err.line, 4);

    let dup_param = format!("{base}[configurations.sku1]\nwidth = 10\nwidth = 20\n");
    let err = Manifest::parse(&dup_param).expect_err("duplicate parameter rejected");
    assert_eq!(err.line, 5);

    let non_finite = format!("{base}[configurations.sku1]\nwidth = inf\n");
    let err = Manifest::parse(&non_finite).expect_err("infinite value rejected");
    assert_eq!(err.line, 4);

    let nan_val = format!("{base}[configurations.sku1]\nwidth = NaN\n");
    let err = Manifest::parse(&nan_val).expect_err("NaN value rejected");
    assert_eq!(err.line, 4);
}

#[test]
fn eval_rust_dsl_with_overrides_applies_const_let_and_part_params_and_refuses_bad_overrides() {
    let mut overrides = BTreeMap::new();
    overrides.insert("BASE_DEPTH".to_owned(), 12.0);
    overrides.insert("width".to_owned(), 45.0);
    overrides.insert("wall".to_owned(), 4.0);
    overrides.insert("flange_h".to_owned(), 25.0);

    let evaluated = eval_rust_dsl_with_overrides(MULTI_SKU_SOURCE, &overrides)
        .expect("overrides evaluate cleanly");
    let rec = &evaluated.document.program[0];
    assert_eq!(rec.params["width"], 45.0);
    assert_eq!(rec.params["height"], 25.0);
    assert_eq!(rec.params["below"], 2.0);
    assert_eq!(rec.params["above"], 2.0);

    let mut nan_overrides = BTreeMap::new();
    nan_overrides.insert("width".to_owned(), f64::NAN);
    let err = eval_rust_dsl_with_overrides(MULTI_SKU_SOURCE, &nan_overrides)
        .expect_err("NaN override must refuse");
    assert!(err.message.contains("finite"), "{err}");

    let mut inf_overrides = BTreeMap::new();
    inf_overrides.insert("width".to_owned(), f64::INFINITY);
    assert!(eval_rust_dsl_with_overrides(MULTI_SKU_SOURCE, &inf_overrides).is_err());

    let mut unknown_overrides = BTreeMap::new();
    unknown_overrides.insert("nonexistent_param".to_owned(), 10.0);
    let err = eval_rust_dsl_with_overrides(MULTI_SKU_SOURCE, &unknown_overrides)
        .expect_err("unknown override key must refuse");
    assert!(err.message.contains("nonexistent_param"), "{err}");
}

#[test]
fn evaluate_configurations_returns_sorted_bom_volume_mass_and_rule_findings() {
    let toml = r#"
[project]
name = "multi"
units = "mm"

[check]
tolerance = "1e-6"
fail_on = ["rule_fail", "unallowed_refusal"]

[configurations.zeta_thin]
width = 20.0
wall = 0.8
flange_h = 10.0

[configurations.alpha_ok]
width = 20.0
wall = 2.5
flange_h = 10.0
"#;
    let manifest = Manifest::parse(toml).expect("manifest parses");
    let outcomes = evaluate_configurations(MULTI_SKU_SOURCE, &manifest, &[Rule::MinWall(mm(1.5))])
        .expect("configurations evaluate");

    assert_eq!(outcomes.len(), 2);
    // Deterministic alphabetical order by configuration name.
    assert_eq!(outcomes[0].name, "alpha_ok");
    assert_eq!(outcomes[1].name, "zeta_thin");

    let ok_sku = &outcomes[0];
    assert!(ok_sku.passed);
    assert_eq!(ok_sku.outcome, Outcome::Ok);
    assert_eq!(ok_sku.bom.len(), 1);
    assert_eq!(ok_sku.bom[0].definition, "bracket");
    assert_eq!(ok_sku.bom[0].quantity, 6); // 3 instances * quantity_each 2
    // Single bracket volume = 20 * 10 * 2.5 = 500 mm^3; 6 instances = 3000 mm^3.
    assert!((ok_sku.part_metrics["bracket"].volume - 500.0).abs() < 1e-4);
    assert!((ok_sku.total_volume - 3000.0).abs() < 1e-3);
    // Density = 0.0027 g/mm^3 -> unit mass 1.35g, total mass 8.10g.
    assert!((ok_sku.part_metrics["bracket"].mass_grams.unwrap() - 1.35).abs() < 1e-4);
    assert!((ok_sku.total_mass_grams.unwrap() - 8.10).abs() < 1e-3);

    let fail_sku = &outcomes[1];
    assert!(!fail_sku.passed);
    assert_eq!(fail_sku.outcome, Outcome::Failed);
    assert!(
        fail_sku
            .findings
            .iter()
            .any(|f| f.outcome == Outcome::Failed && f.subject.contains("min_wall"))
    );
}

#[test]
fn export_configurations_writes_zero_files_when_any_sku_fails_a_rule() {
    let toml = r#"
[project]
name = "multi"
units = "mm"

[check]
tolerance = "1e-6"
fail_on = ["rule_fail", "unallowed_refusal"]

[export]
dir = "out"
formats = ["stl", "step", "3mf"]

[configurations.a_passing]
width = 20.0
wall = 2.5
flange_h = 10.0

[configurations.b_failing]
width = 20.0
wall = 0.9
flange_h = 10.0
"#;
    let manifest = Manifest::parse(toml).expect("manifest parses");
    let out_dir = scratch_dir("atomic-fail");
    assert!(!out_dir.exists());

    let err = export_configurations(
        MULTI_SKU_SOURCE,
        &manifest,
        &[Rule::MinWall(mm(1.5))],
        &out_dir,
    )
    .expect_err("failing SKU must abort all-or-nothing export");

    assert_eq!(err.part, "b_failing");
    assert!(
        !out_dir.exists(),
        "zero files or directories may be written when any SKU fails"
    );

    // Even if out_dir already exists as an empty directory, nothing is written inside it.
    std::fs::create_dir_all(&out_dir).expect("create empty out_dir");
    let _ = export_configurations(
        MULTI_SKU_SOURCE,
        &manifest,
        &[Rule::MinWall(mm(1.5))],
        &out_dir,
    )
    .expect_err("still fails");
    let entries: Vec<_> = std::fs::read_dir(&out_dir).unwrap().collect();
    assert!(
        entries.is_empty(),
        "expected zero entries in out_dir, found {entries:?}"
    );
    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
fn export_configurations_writes_all_skus_and_formats_when_all_pass() {
    let toml = r#"
[project]
name = "multi"
units = "mm"

[check]
tolerance = "1e-6"
fail_on = ["rule_fail", "unallowed_refusal"]

[export]
dir = "out"
formats = ["stl", "step", "3mf"]

[configurations.compact]
width = 20.0
wall = 2.0
flange_h = 10.0

[configurations.wide]
width = 40.0
wall = 3.0
flange_h = 15.0
"#;
    let manifest = Manifest::parse(toml).expect("manifest parses");
    assert_eq!(
        manifest.exports.formats,
        vec![ExportFormat::Stl, ExportFormat::Step, ExportFormat::ThreeMf]
    );

    let out_dir = scratch_dir("atomic-pass");
    let exports = export_configurations(
        MULTI_SKU_SOURCE,
        &manifest,
        &[Rule::MinWall(mm(1.5))],
        &out_dir,
    )
    .expect("all passing SKUs export cleanly");

    assert_eq!(exports.len(), 2);
    assert_eq!(exports[0].name, "compact");
    assert_eq!(exports[1].name, "wide");
    for sku_export in &exports {
        assert_eq!(sku_export.files.len(), 5);
        let assembly =
            cadio_exchange::read_assembly(&sku_export.dir.join("assembly.step")).unwrap();
        assert_eq!(assembly.instances.len(), 6);
        let mut positions: Vec<_> = assembly
            .instances
            .iter()
            .map(|instance| instance.placement.x)
            .collect();
        positions.sort_by(f64::total_cmp);
        assert_eq!(positions, [0., 0., 40., 40., 80., 80.]);
        for path in &sku_export.files {
            assert!(path.exists(), "missing exported file {}", path.display());
            assert!(
                std::fs::metadata(path).unwrap().len() > 0,
                "empty exported file {}",
                path.display()
            );
        }
    }
    assert!(out_dir.join("compact/bracket.stl").exists());
    assert!(out_dir.join("compact/bracket.step").exists());
    assert!(out_dir.join("compact/bracket.3mf").exists());
    assert!(out_dir.join("wide/bracket.stl").exists());
    assert!(out_dir.join("wide/bracket.step").exists());
    assert!(out_dir.join("wide/bracket.3mf").exists());

    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
fn export_configurations_writes_glb_and_gltf_per_sku_and_blocks_atomically_on_rule_fail() {
    let pass_toml = r#"
[project]
name = "multi"
units = "mm"

[check]
tolerance = "1e-6"
fail_on = ["rule_fail", "unallowed_refusal"]

[export]
dir = "out"
formats = ["glb", "gltf"]

[configurations.compact]
width = 20.0
wall = 2.0
flange_h = 10.0

[configurations.wide]
width = 40.0
wall = 3.0
flange_h = 15.0
"#;
    let pass_manifest = Manifest::parse(pass_toml).expect("manifest parses");
    assert_eq!(
        pass_manifest.exports.formats,
        vec![ExportFormat::Glb, ExportFormat::Gltf]
    );

    let out_dir = scratch_dir("gltf-pass");
    let exports = export_configurations(
        MULTI_SKU_SOURCE,
        &pass_manifest,
        &[Rule::MinWall(mm(1.5))],
        &out_dir,
    )
    .expect("all passing SKUs export glb and gltf");
    assert_eq!(exports.len(), 2);

    let compact_glb = cadio_exchange::read_glb_summary(&out_dir.join("compact/bracket.glb"))
        .expect("compact glb");
    let wide_glb =
        cadio_exchange::read_glb_summary(&out_dir.join("wide/bracket.glb")).expect("wide glb");
    // Compact width = 20 mm -> [-0.01, 0.01] m; wide width = 40 mm -> [-0.02, 0.02] m.
    assert!((compact_glb.bounds_max[0] - compact_glb.bounds_min[0] - 0.02).abs() < 1e-5);
    assert!((wide_glb.bounds_max[0] - wide_glb.bounds_min[0] - 0.04).abs() < 1e-5);
    assert_eq!(compact_glb.material_count, 1);

    let wide_gltf =
        std::fs::read_to_string(out_dir.join("wide/bracket.gltf")).expect("wide gltf json");
    assert!(wide_gltf.contains("\"version\":\"2.0\""), "{wide_gltf}");
    assert!(
        wide_gltf.contains("\"pbrMetallicRoughness\""),
        "{wide_gltf}"
    );
    assert!(
        wide_gltf.contains("data:application/octet-stream;base64,"),
        "{wide_gltf}"
    );
    let _ = std::fs::remove_dir_all(&out_dir);

    // Failing rule in second SKU leaves zero glb/gltf files across all SKUs.
    let fail_toml = r#"
[project]
name = "multi"
units = "mm"

[check]
tolerance = "1e-6"
fail_on = ["rule_fail", "unallowed_refusal"]

[export]
dir = "out"
formats = ["glb", "gltf"]

[configurations.a_passing]
width = 20.0
wall = 2.0
flange_h = 10.0

[configurations.b_failing]
width = 20.0
wall = 0.8
flange_h = 10.0
"#;
    let fail_manifest = Manifest::parse(fail_toml).expect("fail manifest parses");
    let fail_dir = scratch_dir("gltf-fail");
    let err = export_configurations(
        MULTI_SKU_SOURCE,
        &fail_manifest,
        &[Rule::MinWall(mm(1.5))],
        &fail_dir,
    )
    .expect_err("failing SKU must block glb/gltf export");
    assert_eq!(err.part, "b_failing");
    assert!(
        !fail_dir.exists(),
        "zero GLB/glTF files or directories written on SKU rule failure"
    );
}

#[test]
fn export_configurations_writes_drawings_per_sku_and_blocks_atomically_on_rule_fail() {
    let pass_toml = r#"
[project]
name = "multi"
units = "mm"

[check]
tolerance = "1e-6"
fail_on = ["rule_fail", "unallowed_refusal"]

[export]
dir = "out"
formats = ["pdf", "svg", "dxf"]

[configurations.compact]
width = 20.0
wall = 2.0
flange_h = 10.0

[configurations.wide]
width = 40.0
wall = 3.0
flange_h = 15.0
"#;
    let pass_manifest = Manifest::parse(pass_toml).expect("manifest parses");
    assert_eq!(
        pass_manifest.exports.formats,
        vec![ExportFormat::Pdf, ExportFormat::Svg, ExportFormat::Dxf]
    );

    let out_dir = scratch_dir("pdf-pass");
    let exports = export_configurations(
        MULTI_SKU_SOURCE,
        &pass_manifest,
        &[Rule::MinWall(mm(1.5))],
        &out_dir,
    )
    .expect("all passing SKUs export pdf");
    assert_eq!(exports.len(), 2);

    for (sku, width) in [("compact", "20.00"), ("wide", "40.00")] {
        let dir = out_dir.join(sku);
        let svg = std::fs::read_to_string(dir.join("bracket.svg")).unwrap();
        assert!(svg.contains(&format!(">bracket-{sku}</text>")));
        assert!(svg.contains(&format!(">{width}</text>")));
        let dxf = cadio_exchange::read_dxf(&dir.join("bracket.dxf")).unwrap();
        let texts: Vec<_> = dxf
            .entities
            .iter()
            .filter_map(|entity| match entity {
                cadio_exchange::DxfEntity::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            texts.contains(&format!("bracket-{sku}").as_str()),
            "{texts:?}"
        );
        assert!(texts.contains(&width), "{texts:?}");
    }
    let compact_pdf = std::fs::read(out_dir.join("compact/bracket.pdf")).expect("compact pdf");
    assert!(compact_pdf.starts_with(b"%PDF-1.4\n"));
    assert!(compact_pdf.ends_with(b"%%EOF\n"));
    let compact_text = String::from_utf8_lossy(&compact_pdf);
    assert!(compact_text.contains("(multi \\(compact\\) - bracket) Tj"));
    assert!(compact_text.contains("(bracket-compact) Tj"));
    assert!(compact_text.contains("(20.00) Tj"));

    let wide_pdf = std::fs::read(out_dir.join("wide/bracket.pdf")).expect("wide pdf");
    assert!(wide_pdf.starts_with(b"%PDF-1.4\n"));
    assert!(wide_pdf.ends_with(b"%%EOF\n"));
    let wide_text = String::from_utf8_lossy(&wide_pdf);
    assert!(wide_text.contains("(multi \\(wide\\) - bracket) Tj"));
    assert!(wide_text.contains("(bracket-wide) Tj"));
    assert!(wide_text.contains("(40.00) Tj"));
    let _ = std::fs::remove_dir_all(&out_dir);

    // Failing rule in second SKU leaves zero PDF or sibling files across all SKUs.
    let fail_toml = r#"
[project]
name = "multi"
units = "mm"

[check]
tolerance = "1e-6"
fail_on = ["rule_fail", "unallowed_refusal"]

[export]
dir = "out"
formats = ["pdf", "step"]

[configurations.a_passing]
width = 20.0
wall = 2.0
flange_h = 10.0

[configurations.b_failing]
width = 20.0
wall = 0.8
flange_h = 10.0
"#;
    let fail_manifest = Manifest::parse(fail_toml).expect("fail manifest parses");
    let fail_dir = scratch_dir("pdf-fail");
    let err = export_configurations(
        MULTI_SKU_SOURCE,
        &fail_manifest,
        &[Rule::MinWall(mm(1.5))],
        &fail_dir,
    )
    .expect_err("failing SKU must block pdf export");
    assert_eq!(err.part, "b_failing");
    assert!(
        !fail_dir.exists(),
        "zero PDF or sibling files or directories written on SKU rule failure"
    );
}

#[test]
fn project_and_rule_checks_follow_the_selected_row_and_keep_the_base_formula() {
    let source = r#"
        use cadio_design::Part;
        pub fn motor() -> Part {
            let description = 30.0;
            let width = description * 2.0;
            Part::new("motor").box_("stock", width, 36.0, 4.0, 4.0)
        }
    "#;
    let manifest = Manifest::parse(
        r#"
        [project]
        units = "mm"
        [design]
        active_configuration = "wide.2"
        [configurations."wide.2"]
        meta.description = "电机 #2 \"机座\"" # double width
        description = 35
    "#,
    )
    .unwrap();
    let selected = cadio_design::config::configured_project(source, &manifest).unwrap();
    let mut doc = selected.document;
    assert_eq!(
        doc.configurations["wide.2"].description.as_deref(),
        Some("电机 #2 \"机座\"")
    );
    assert_eq!(doc.program[0].params["width"], 70.);
    assert_eq!(
        cadio_kernel::mass::volume(&selected.parts[0].body().unwrap()),
        20160.
    );
    doc.active_configuration = None;
    doc.resolve_bindings().unwrap();
    assert_eq!(doc.program[0].params["width"], 60.);
}

#[test]
fn local_input_names_in_different_parts_use_their_document_identities() {
    let source = r#"
        use cadio_design::Part;
        pub fn plate() -> Part {
            let width = 60.0;
            Part::new("plate").box_("stock",width,36.0,4.0,4.0)
        }
        pub fn rail() -> Part {
            let width = 20.0;
            Part::new("rail").box_("stock",width,36.0,4.0,4.0)
        }
    "#;
    for (key, value, expected) in [
        ("width", 70., [70., 20.]),
        ("rail_width", 24., [60., 24.]),
        ("width", 20., [20., 20.]),
    ] {
        let manifest = Manifest::parse(&format!(
            "[project]\nunits = \"mm\"\n[configurations.test]\n{key} = {value}\n"
        ))
        .unwrap();
        let outcome = evaluate_configurations(source, &manifest, &[])
            .unwrap()
            .remove(0);
        let doc = &outcome.design.document;
        assert_eq!(doc.bindings["rail/stock.width"], "rail_width");
        for (index, width) in expected.into_iter().enumerate() {
            assert_eq!(doc.program[index].params["width"], width);
            assert_eq!(outcome.bom[index].unit_volume, width * 288.);
        }
    }
}

#[test]
fn validate_only_the_selected_geometry_and_preserve_unselected_expressions() {
    let source = r#"
        use cadio_design::Part;
        pub fn plate() -> Part {
            let width = 0.0;
            Part::new("plate")
                .param("pitch", "4")
                .params([("depth", "pitch * 2")])
                .box_("blank", width, 10.0, 1.0, 1.0)
                .bind("blank.height", "depth")
        }
    "#;
    let mut manifest = Manifest::parse(
        r#"
        [project]
        units = "mm"
        [design]
        active_configuration = "working"
        [configurations.working]
        width = 20
        pitch = 5
        depth = 12
        [configurations.empty]
        width = 0
    "#,
    )
    .unwrap();
    let row = &manifest.configurations["working"];
    let direct = eval_rust_dsl_with_overrides(source, &row.parameters).unwrap();
    let selected = cadio_design::config::configured_project(source, &manifest).unwrap();
    assert_eq!(selected.document.program, direct.document.program);
    assert_eq!(
        cadio_kernel::mass::volume(&selected.parts[0].body().unwrap()),
        480.
    );
    let mut doc = selected.document;
    doc.active_configuration = None;
    doc.resolve_bindings().unwrap();
    assert_eq!(doc.program[0].params["width"], 0.);
    assert_eq!(doc.program[0].params["height"], 8.);
    manifest.active_configuration = Some("empty".into());
    let err = cadio_design::config::configured_project(source, &manifest).unwrap_err();
    assert!(err.contains("empty") && err.contains("width"), "{err}");
}

const NESTED: &str = r#"use cadio_design::{Assembly,Part,Placement,mm};
pub fn plate()->Part {
    let width=60.0;
    Part::new("plate").box_("stock",width,36.0,4.0,4.0)
}
pub fn carrier()->Result<Assembly,String> {
    let mut assembly=Assembly::new("carrier");
    assembly=assembly.place("plate",Placement::at(mm(12.0),mm(0.0),mm(0.0)),2)?;
    Ok(assembly)
}
pub fn module()->Result<Assembly,String> {
    let mut assembly=Assembly::new("module");
    assembly=assembly.place("carrier",Placement::at(mm(80.0),mm(0.0),mm(0.0)).turned(90.0),3)?;
    Ok(assembly)
}"#;

fn mounted_plate() -> Manifest {
    Manifest::parse("[project]\nname=\"mount\"\nunits=\"mm\"\n[configurations.wide]\nwidth=70\n[export]\nformats=[\"step\"]\n").expect("mounted plate manifest")
}

#[test]
fn configured_entries_must_name_a_built_part_or_assembly() {
    let mut manifest = mounted_plate();
    manifest.entries = vec!["plate".into(), "carrier".into(), "module".into()];
    manifest.active_configuration = Some("wide".into());
    let design = cadio_design::config::configured_project(NESTED, &manifest).unwrap();
    evaluate_configurations(NESTED, &manifest, &[]).unwrap();

    manifest.entries.push("missing".into());
    let dir = scratch_dir("missing-entry");
    let errors = [
        cadio_design::emit_with_assemblies(&design.parts, &design.assemblies, &manifest)
            .unwrap_err(),
        cadio_design::config::configured_project(NESTED, &manifest).unwrap_err(),
        export_configurations(NESTED, &manifest, &[], &dir)
            .unwrap_err()
            .reason,
    ];
    for error in errors {
        assert!(
            error.contains("missing") && error.contains("does not build"),
            "{error}"
        );
    }
    assert!(!dir.exists());
}

#[test]
fn nested_counts_agree_across_compiled_and_evaluated_placements_and_bills() {
    let manifest = mounted_plate();
    let result = evaluate_configurations(NESTED, &manifest, &[])
        .unwrap()
        .remove(0);
    let design = &result.design;
    let compiled =
        cadio_design::emit_with_assemblies(&design.parts, &design.assemblies, &manifest).unwrap();
    let placement = design.document.program.last().unwrap();
    assert_eq!(placement.id, "module/carrier/plate#1");
    assert_eq!(placement.params, compiled.program.last().unwrap().params);
    assert_eq!(placement.params["quantity"], 6);
    let pose: cadio_model::commands::OccurrenceParams =
        serde_json::from_value(placement.params.clone()).unwrap();
    assert_eq!(pose.x, 12.);
    let world = pose.world_placement();
    assert_eq!(world.x, 80.);
    assert_eq!(world.y, 12.);
    assert_eq!(world.spin, 90.);
    assert_eq!(result.bom[0].quantity, 6);
    assert!((result.total_volume - 120960.0).abs() < 1e-6);
}

#[test]
fn invalid_assembly_paths_stop_the_batch_before_writing() {
    let dir = scratch_dir("invalid_paths");
    for (source, reason) in [
        (NESTED.replace(",3)?", ",5000)?"), "10000"),
        (
            NESTED.replace("place(\"plate\"", "place(\"module\""),
            "cycle",
        ),
        (
            NESTED.replace("place(\"plate\"", "place(\"unknown\""),
            "unknown",
        ),
    ] {
        let error = export_configurations(&source, &mounted_plate(), &[], &dir).unwrap_err();
        assert!(error.reason.contains(reason), "{error:?}");
        assert!(!dir.exists());
    }
}

#[test]
fn nested_step_keeps_mounts_and_matches_the_sku_bill() {
    let dir = scratch_dir("nested-step");
    let sku = export_configurations(NESTED, &mounted_plate(), &[], &dir)
        .unwrap()
        .remove(0);
    let path = sku.dir.join("assembly.step");
    assert!(sku.files.contains(&path));
    let bill: serde_json::Value =
        serde_json::from_slice(&std::fs::read(sku.dir.join("bom.json")).unwrap()).unwrap();
    assert_eq!(bill["configuration"], "wide");
    assert_eq!(bill["rows"][0]["definition"], "plate");
    assert_eq!(bill["rows"][0]["quantity"], 6);
    assert_eq!(bill["total_volume"], sku.outcome.total_volume);
    assert!(sku.files.contains(&sku.dir.join("plate.step")));
    let model = cadio_exchange::read_assembly(&path).unwrap();
    assert_eq!(model.instances.len(), 6);
    let mut mounts = std::collections::BTreeSet::new();
    let mut total = 0.;
    for part in &model.instances {
        assert_eq!(part.name, "plate");
        let parents: Vec<_> = part.parents.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(parents, ["module", "carrier"]);
        mounts.insert(&part.parents[1].usage);
        assert!((part.placement.x - 80.).abs() < 1e-8 && (part.placement.y - 12.).abs() < 1e-8);
        assert!((part.placement.spin - 90.).abs() < 1e-8);
        total += cadio_kernel::mass::volume(&part.body);
    }
    assert_eq!(mounts.len(), 3);
    assert!((total - sku.outcome.total_volume).abs() < 1e-6);
    if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
        assert!(
            std::process::Command::new(reader)
                .arg(path)
                .args(["36", "120960"])
                .args(["80", "12", "0"].repeat(6))
                .status()
                .unwrap()
                .success()
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_assembly_path_collision_blocks_every_sku() {
    let dir = scratch_dir("assembly-collision");
    let source = NESTED.replace("\"plate\"", "\"Assembly\"");
    let error = export_configurations(&source, &mounted_plate(), &[], &dir).unwrap_err();
    assert!(error.reason.contains("assembly.step"), "{error:?}");
    assert!(!dir.exists());
}

#[test]
fn unequal_counts_under_repeated_mounts_cannot_lift_as_a_flat_assembly() {
    let mut doc = cadio_design::eval_rust_dsl(NESTED).unwrap().document;
    doc.program.last_mut().unwrap().params["quantity"] = 5.into();
    let lifted = cadio_design::lift_document(&doc);
    assert!(!lifted.is_complete());
    assert!(!lifted.source.contains("assembly.place("));
}

#[test]
fn lifting_repeated_carriers_restores_one_definition_and_local_counts() {
    let source=NESTED.replace(".turned(90.0),3)?;",".turned(90.0),3)?;\n    assembly=assembly.place(\"carrier\",Placement::at(mm(-80.0),mm(0.0),mm(0.0)).turned(-90.0),1)?;");
    let original = cadio_design::eval_rust_dsl(&source).unwrap().document;
    let lifted = cadio_design::lift_document(&original);
    assert!(lifted.is_complete(), "{:?}", lifted.unlifted);
    assert_eq!(
        lifted.source.matches("Assembly::new(\"carrier\")").count(),
        1
    );
    let design = cadio_design::eval_rust_dsl(&lifted.source).unwrap();
    assert_eq!(design.assemblies.len(), 2);
    for (before, after) in original.program.iter().zip(&design.document.program) {
        assert_eq!(before.id, after.id, "{}", lifted.source);
        assert_eq!(before.params, after.params);
    }
    let sku = evaluate_configurations(&lifted.source, &mounted_plate(), &[])
        .unwrap()
        .remove(0);
    assert_eq!(sku.bom[0].quantity, 8);
    assert!((sku.total_volume - 161280.).abs() < 1e-6);
}

#[test]
fn variant_directories_cannot_overwrite_a_sibling_on_case_insensitive_volumes() {
    let dir = scratch_dir("case");
    let mut manifest = mounted_plate();
    manifest
        .configurations
        .insert("Wide".into(), manifest.configurations["wide"].clone());
    let error = export_configurations(NESTED, &manifest, &[], &dir).unwrap_err();
    assert!(error.reason.contains("case"));
    assert!(!dir.exists());
}

#[test]
fn shared_carriers_must_agree_on_the_binding_even_when_values_match() {
    let source = NESTED
        .replace("mm(12.0)", "mm(offset)")
        .replace(
            "let mut assembly=Assembly::new(\"carrier\");",
            "let offset=12.0; let mut assembly=Assembly::new(\"carrier\");",
        )
        .replace(
            ".turned(90.0),3)?;",
            ".turned(90.0),3)?;\n    assembly=assembly.place(\"carrier\",Placement::origin(),1)?;",
        );
    let mut doc = cadio_design::eval_rust_dsl(&source).unwrap().document;
    let lifted = cadio_design::lift_document(&doc);
    assert!(lifted.is_complete(), "{:?}", lifted.unlifted);
    assert_eq!(
        doc.bindings,
        cadio_design::eval_rust_dsl(&lifted.source)
            .unwrap()
            .document
            .bindings
    );
    let id = &doc.program.last().unwrap().id;
    assert!(doc.bindings.remove(&format!("{id}.x")).is_some());
    let refused = cadio_design::lift_document(&doc);
    assert!(!refused.is_complete());
    assert!(!refused.source.contains("assembly.place("));
}
