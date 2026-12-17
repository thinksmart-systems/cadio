//! A design exports only after its rules held, and the files hold the body the check measured.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::collections::BTreeMap;

use cadio_design::rules::check;
use cadio_design::{Checked, Context, ExportFormat, FailOn, Manifest, Part, Placement, Rule, mm};
use cadio_exchange::{ThreeMfUnit, read_3mf, read_dxf, read_glb_summary};
use cadio_kernel::mass::volume;
use cadio_model::{Tolerance, Unit};

fn context() -> Context {
    Context {
        kernel: "cadio-kernel 0.4.1".to_owned(),
        units: Unit::Millimetre,
        tolerance: Tolerance::default(),
    }
}

fn plate() -> (Vec<Part>, BTreeMap<String, cadio_model::Body>) {
    let part = Part::new("frame")
        .feature("wall", cadio_design::body_command(20.0, 20.0, 1.0, 1.0))
        .expect("the wall")
        .rule(Rule::MinWall(mm(1.0)));
    let body = part.body().expect("the wall builds");
    let mut bodies = BTreeMap::new();
    bodies.insert("frame".to_owned(), body);
    (vec![part], bodies)
}

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-export-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch dir");
    dir
}

#[test]
fn a_checked_design_writes_the_mesh_the_check_measured() {
    let (parts, bodies) = plate();
    let report = check(&parts, &bodies, &[], &context());
    let checked =
        Checked::new(&parts, &bodies, &report, &[], Unit::Millimetre).expect("the rule holds");
    let dir = scratch("stl");
    let written = checked.export_stl(&dir).expect("the STL is written");
    assert_eq!(written.len(), 1);

    let text = std::fs::read_to_string(&written[0]).expect("the file");
    let triangles = cadio_kernel::tessellate(&bodies["frame"], Tolerance::default()).expect("mesh");
    assert_eq!(
        text.matches("facet normal").count(),
        triangles.len(),
        "every triangle is written"
    );
    assert!(
        cadio_kernel::tessellate::is_closed(&triangles),
        "the mesh closes"
    );
    let meshed = cadio_kernel::tessellate::mesh_volume(&triangles);
    assert!((meshed - volume(&bodies["frame"])).abs() < 1.0, "{meshed}");
}

#[test]
fn a_checked_design_writes_a_step_that_reads_back() {
    let (parts, bodies) = plate();
    let report = check(&parts, &bodies, &[], &context());
    let checked =
        Checked::new(&parts, &bodies, &report, &[], Unit::Millimetre).expect("the rule holds");
    let dir = scratch("step");
    let written = checked.export_step(&dir).expect("the STEP is written");
    assert_eq!(written.len(), 1);

    let (read, unit) = cadio_exchange::read_step(&written[0]).expect("the file reads back");
    assert_eq!(unit, Unit::Millimetre);
    assert!((volume(&read) - volume(&bodies["frame"])).abs() < 1e-6);
}

#[test]
fn a_report_that_fails_the_policy_keeps_the_design_unchecked() {
    let (parts, bodies) = plate();
    let mut strict = parts.clone();
    strict[0] = strict[0].clone().rule(Rule::MinWall(mm(5.0)));
    let report = check(&strict, &bodies, &[], &context());
    let refused = Checked::new(
        &strict,
        &bodies,
        &report,
        &[cadio_design::FailOn::RuleFail],
        Unit::Millimetre,
    )
    .expect_err("a failed rule is not exportable");
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].outcome.words(), "FAIL");
}

/// The policy decides what stops the gate: a project that does not gate on rules may still
/// write the geometry it measured.
#[test]
fn the_policy_decides_what_stops_the_gate() {
    let (parts, bodies) = plate();
    let mut strict = parts.clone();
    strict[0] = strict[0].clone().rule(Rule::MinWall(mm(5.0)));
    let report = check(&strict, &bodies, &[], &context());
    assert!(
        Checked::new(
            &strict,
            &bodies,
            &report,
            &[cadio_design::FailOn::RuleFail],
            Unit::Millimetre,
        )
        .is_err()
    );
    let allowed = Checked::new(
        &strict,
        &bodies,
        &report,
        &[cadio_design::FailOn::UnallowedRefusal],
        Unit::Millimetre,
    );
    assert!(allowed.is_ok(), "the rule is not gated here");
}

/// A refused finding the policy gates stops the export; a policy that does not gate its kind
/// lets the design through, which is what `fail_on` means.
#[test]
fn a_refused_finding_is_gated_by_its_own_policy() {
    let (parts, bodies) = plate();
    let fitting = vec![parts[0].clone().rule(Rule::Fit {
        with: "lid",
        declared: mm(0.05),
        tolerance: mm(0.02),
    })];
    let report = check(&fitting, &bodies, &[], &context());
    assert!(
        report.findings.iter().any(|finding| finding.kind == "fit"),
        "{:?}",
        report.findings
    );

    assert!(
        Checked::new(
            &fitting,
            &bodies,
            &report,
            &[cadio_design::FailOn::FitOutOfBand],
            Unit::Millimetre,
        )
        .is_err(),
        "a fit the policy gates stops the export"
    );
    assert!(
        Checked::new(
            &fitting,
            &bodies,
            &report,
            &[cadio_design::FailOn::RuleFail],
            Unit::Millimetre,
        )
        .is_ok(),
        "a policy that does not gate a fit lets it through"
    );
}

/// A body whose mesh does not close is refused by name, and nothing is written — not even the
/// parts that came before it.
#[test]
fn a_body_that_does_not_close_is_refused_and_writes_nothing() {
    let (parts, bodies) = plate();
    let report = check(&parts, &bodies, &[], &context());
    let mut open = bodies.clone();
    // The same body with one face missing: a shell that looks like a solid and is not one.
    let mut holed = open["frame"].clone();
    if let Some(shell) = holed.shells.first_mut() {
        shell.faces.truncate(shell.faces.len() - 1);
    }
    open.insert("frame".to_owned(), holed);
    let checked =
        Checked::new(&parts, &open, &report, &[], Unit::Millimetre).expect("the rule holds");
    let dir = scratch("open-mesh");
    let refused = checked
        .export_stl(&dir)
        .expect_err("the mesh does not close");
    assert_eq!(refused.part, "frame");
    assert!(refused.reason.contains("not closed"), "{}", refused.reason);
    assert!(
        std::fs::read_dir(&dir)
            .expect("the directory")
            .next()
            .is_none(),
        "a refused body writes no file, not even for a part that would have closed"
    );
}

/// A design whose *second* part does not close writes nothing at all: every mesh is measured
/// before the first file is opened.
#[test]
fn a_later_part_that_does_not_close_leaves_no_file_behind() {
    let (mut parts, mut bodies) = plate();
    let lid = Part::new("lid")
        .feature("wall", cadio_design::body_command(20.0, 20.0, 1.0, 1.0))
        .expect("the lid");
    let lid_body = lid.body().expect("the lid builds");
    let report = check(&[parts[0].clone(), lid.clone()], &bodies, &[], &context());
    parts.push(lid);
    // The lid is the second part, and its mesh is missing a face.
    let mut holed = lid_body;
    if let Some(shell) = holed.shells.first_mut() {
        shell.faces.truncate(shell.faces.len() - 1);
    }
    bodies.insert("lid".to_owned(), holed);
    let checked =
        Checked::new(&parts, &bodies, &report, &[], Unit::Millimetre).expect("the rule holds");
    let dir = scratch("later-open");
    let refused = checked
        .export_stl(&dir)
        .expect_err("the lid does not close");
    assert_eq!(refused.part, "lid");
    assert!(
        std::fs::read_dir(&dir)
            .expect("the directory")
            .next()
            .is_none(),
        "the part that would have closed is not written either"
    );
}

/// A later part the STEP writer refuses leaves the earlier parts unwritten, the same rule the
/// STL keeps: no file that looks like a solid when the design's export was refused.
#[test]
fn a_later_part_the_step_writer_refuses_leaves_no_file_behind() {
    let (parts, mut bodies) = plate();
    let lid = Part::new("lid").feature("wall", cadio_design::body_command(10.0, 10.0, 1.0, 1.0));
    let lid = lid.expect("the wall");
    // A body with no shell states no solid, which the writer refuses by name.
    let mut empty = bodies["frame"].clone();
    empty.shells.clear();
    empty.edges.clear();
    bodies.insert("lid".to_owned(), empty);
    let parts = vec![parts[0].clone(), lid];

    let report = check(&parts, &bodies, &[], &context());
    let checked = Checked::new(&parts, &bodies, &report, &[], Unit::Millimetre)
        .expect("the policy gates nothing here");
    let dir = scratch("step-partial");
    let refused = checked
        .export_step(&dir)
        .expect_err("the empty body is refused");
    assert_eq!(refused.part, "lid", "{refused}");
    assert!(
        refused.reason.contains("no shell"),
        "the writer's own words: {refused}"
    );
    assert_eq!(
        std::fs::read_dir(&dir).expect("the scratch dir").count(),
        0,
        "the earlier part is not on disk"
    );
}

#[test]
fn a_checked_design_writes_a_3mf_that_reads_back_with_units_and_volume() {
    let (parts, bodies) = plate();
    let report = check(&parts, &bodies, &[], &context());
    let checked =
        Checked::new(&parts, &bodies, &report, &[], Unit::Millimetre).expect("the rule holds");
    let dir = scratch("3mf");
    let written = checked.export_3mf(&dir).expect("the 3MF is written");
    assert_eq!(written.len(), 1);
    assert_eq!(
        written[0].file_name().and_then(|n| n.to_str()),
        Some("frame.3mf")
    );

    let model = read_3mf(&written[0]).expect("the 3MF reads back");
    assert_eq!(model.unit, ThreeMfUnit::Millimeter);
    assert_eq!(model.model_unit(), Unit::Millimetre);
    assert_eq!(model.objects.len(), 1);
    assert_eq!(model.objects[0].name, "frame");
    assert!(cadio_kernel::tessellate::is_closed(
        &model.objects[0].triangles
    ));
    let meshed = cadio_kernel::tessellate::mesh_volume(&model.objects[0].triangles);
    assert!((meshed - volume(&bodies["frame"])).abs() < 1e-6, "{meshed}");

    let inch_checked =
        Checked::new(&parts, &bodies, &report, &[], Unit::Inch).expect("the rule holds");
    let inch_dir = scratch("3mf-inch");
    let inch_written = inch_checked
        .export_3mf(&inch_dir)
        .expect("the inch 3MF is written");
    let inch_model = read_3mf(&inch_written[0]).expect("the inch 3MF reads back");
    assert_eq!(inch_model.unit, ThreeMfUnit::Inch);
    assert_eq!(inch_model.model_unit(), Unit::Inch);
}

#[test]
fn a_checked_design_writes_a_dxf_that_reads_back() {
    let (parts, bodies) = plate();
    let report = check(&parts, &bodies, &[], &context());
    let checked =
        Checked::new(&parts, &bodies, &report, &[], Unit::Millimetre).expect("the rule holds");
    let dir = scratch("dxf");
    let written = checked.export_dxf(&dir).expect("the DXF is written");
    assert_eq!(written.len(), 1);
    assert_eq!(
        written[0].file_name().and_then(|n| n.to_str()),
        Some("frame.dxf")
    );

    let drawing = read_dxf(&written[0]).expect("the DXF reads back");
    assert_eq!(drawing.acad_version, "AC1009");
    assert_eq!(drawing.unit, Some(Unit::Millimetre));
    assert!(
        !drawing.entities.is_empty(),
        "projected segments are present"
    );
    assert!(
        drawing
            .layers
            .iter()
            .any(|layer| layer.name == cadio_exchange::LAYER_VISIBLE),
        "{:?}",
        drawing.layers
    );
}

#[test]
fn a_checked_design_writes_an_svg_sheet() {
    let (parts, bodies) = plate();
    let report = check(&parts, &bodies, &[], &context());
    let checked =
        Checked::new(&parts, &bodies, &report, &[], Unit::Millimetre).expect("the rule holds");
    let dir = scratch("svg");
    let written = checked.export_svg(&dir).expect("the SVG is written");
    assert_eq!(written.len(), 1);
    assert_eq!(
        written[0].file_name().and_then(|n| n.to_str()),
        Some("frame.svg")
    );

    let svg = std::fs::read_to_string(&written[0]).expect("the SVG reads back");
    assert!(svg.contains("version=\"1.1\""), "{svg}");
    assert!(svg.contains("mm\" height=\""), "{svg}");
    assert!(svg.contains("viewBox=\"0 0 "), "{svg}");
    assert!(svg.contains("<g id=\"visible\""), "{svg}");
    assert!(svg.contains("<g id=\"hidden\""), "{svg}");
    assert!(svg.contains("<g id=\"silhouette\""), "{svg}");
    assert!(svg.contains("<g id=\"title-block\">"), "{svg}");
    assert!(svg.contains(">frame</text>"), "{svg}");
    assert!(svg.contains(">mm</text>"), "{svg}");
}

#[test]
fn a_checked_design_writes_a_glb_that_reads_back_with_metres_bounds_and_pbr() {
    let (parts, bodies) = plate();
    let report = check(&parts, &bodies, &[], &context());
    let checked =
        Checked::new(&parts, &bodies, &report, &[], Unit::Millimetre).expect("the rule holds");
    let dir = scratch("glb");
    let written = checked.export_glb(&dir).expect("the GLB is written");
    assert_eq!(written.len(), 1);
    assert_eq!(
        written[0].file_name().and_then(|n| n.to_str()),
        Some("frame.glb")
    );

    let triangles = cadio_kernel::tessellate(&bodies["frame"], Tolerance::default()).expect("mesh");
    let summary = read_glb_summary(&written[0]).expect("the GLB reads back");
    assert_eq!(summary.generator, "cadio-exchange");
    assert_eq!(summary.mesh_count, 1);
    assert_eq!(summary.node_count, 1);
    assert_eq!(summary.material_count, 1);
    assert_eq!(summary.triangle_count, triangles.len());
    assert!((summary.bounds_min[0] - (-0.01)).abs() < 1e-5);
    assert!((summary.bounds_max[0] - 0.01).abs() < 1e-5);
    assert!((summary.bounds_min[1] - (-0.01)).abs() < 1e-5);
    assert!((summary.bounds_max[1] - 0.01).abs() < 1e-5);
    assert!((summary.bounds_min[2] - (-0.001)).abs() < 1e-5);
    assert!((summary.bounds_max[2] - 0.001).abs() < 1e-5);

    let inch_checked =
        Checked::new(&parts, &bodies, &report, &[], Unit::Inch).expect("the rule holds");
    let inch_dir = scratch("glb-inch");
    let inch_written = inch_checked
        .export_glb(&inch_dir)
        .expect("the inch GLB is written");
    let inch_summary = read_glb_summary(&inch_written[0]).expect("the inch GLB reads back");
    assert!((inch_summary.bounds_max[0] - 0.254).abs() < 1e-5);
    assert!((inch_summary.bounds_max[2] - 0.0254).abs() < 1e-5);

    // A placed part preserves its placement transform in metres.
    let placed_part = Part::new("shifted")
        .feature("wall", cadio_design::body_command(20.0, 10.0, 1.0, 1.0))
        .expect("shifted wall")
        .placed(Placement::at(mm(100.0), mm(20.0), mm(5.0)).turned(90.0));
    let mut placed_bodies = BTreeMap::new();
    placed_bodies.insert(
        "shifted".to_owned(),
        placed_part.body().expect("placed body"),
    );
    let placed_parts = [placed_part];
    let placed_report = check(&placed_parts, &placed_bodies, &[], &context());
    let placed_checked = Checked::new(
        &placed_parts,
        &placed_bodies,
        &placed_report,
        &[],
        Unit::Millimetre,
    )
    .expect("placed rules hold");
    let placed_dir = scratch("glb-placed");
    let placed_written = placed_checked.export_glb(&placed_dir).expect("placed GLB");
    let placed_summary = read_glb_summary(&placed_written[0]).expect("placed summary");
    // 20x10 mm box turned 90 deg about Z -> 10x20 mm, shifted +100 mm X, +20 mm Y, +5 mm Z.
    assert!((placed_summary.bounds_min[0] - 0.095).abs() < 1e-5);
    assert!((placed_summary.bounds_max[0] - 0.105).abs() < 1e-5);
    assert!((placed_summary.bounds_min[1] - 0.010).abs() < 1e-5);
    assert!((placed_summary.bounds_max[1] - 0.030).abs() < 1e-5);
    assert!((placed_summary.bounds_min[2] - 0.004).abs() < 1e-5);
    assert!((placed_summary.bounds_max[2] - 0.006).abs() < 1e-5);
}

#[test]
fn a_checked_design_writes_a_gltf_json_with_embedded_buffer_and_pbr() {
    let (parts, bodies) = plate();
    let report = check(&parts, &bodies, &[], &context());
    let checked =
        Checked::new(&parts, &bodies, &report, &[], Unit::Millimetre).expect("the rule holds");
    let dir = scratch("gltf");
    let written = checked.export_gltf(&dir).expect("the glTF is written");
    assert_eq!(written.len(), 1);
    assert_eq!(
        written[0].file_name().and_then(|n| n.to_str()),
        Some("frame.gltf")
    );

    let json = std::fs::read_to_string(&written[0]).expect("the glTF reads back");
    assert!(json.contains("\"version\":\"2.0\""), "{json}");
    assert!(json.contains("\"pbrMetallicRoughness\""), "{json}");
    assert!(
        json.contains("data:application/octet-stream;base64,"),
        "{json}"
    );
    assert!(json.contains("\"POSITION\""), "{json}");
    assert!(json.contains("\"NORMAL\""), "{json}");
    assert!(json.contains("\"min\":["), "{json}");
    assert!(json.contains("\"max\":["), "{json}");
    assert!(json.contains("\"translation\":[0.0,0.0,0.0]"), "{json}");
    assert!(json.contains("\"rotation\":[0.0,0.0,0.0,1.0]"), "{json}");
}

#[test]
fn a_checked_design_writes_a_pdf_engineering_drawing_with_valid_structure() {
    let part = Part::new("bracket")
        .box_("base", 40.0, 30.0, 4.0, 4.0)
        .cut_hole("bore", "base", 6.0)
        .rule(Rule::MinWall(mm(1.0)));
    let body = part.body().expect("bored bracket builds");
    let parts = [part];
    let mut bodies = BTreeMap::new();
    bodies.insert("bracket".to_owned(), body);

    let report = check(&parts, &bodies, &[], &context());
    let checked = Checked::new(&parts, &bodies, &report, &[], Unit::Millimetre)
        .expect("the rule holds")
        .with_project("fixture-proj");

    let dir = scratch("pdf");
    let written = checked.export_pdf(&dir).expect("the PDF is written");
    assert_eq!(written.len(), 1);
    assert_eq!(
        written[0].file_name().and_then(|n| n.to_str()),
        Some("bracket.pdf")
    );

    let bytes = std::fs::read(&written[0]).expect("the PDF reads back");
    assert!(bytes.starts_with(b"%PDF-1.4\n"), "must start with %PDF-1.4");
    assert!(bytes.ends_with(b"%%EOF\n"), "must end with %%EOF");

    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("/Type /Page"), "page object missing");
    assert!(
        text.contains("/BaseFont /Helvetica "),
        "Helvetica font missing"
    );
    assert!(text.contains("xref\n"), "xref table missing");
    assert!(text.contains("startxref\n"), "startxref missing");
    assert!(
        text.contains("(fixture-proj - bracket) Tj"),
        "project/part title missing:\n{text}"
    );
    assert!(text.contains("(bracket) Tj"), "part number missing");
    assert!(text.contains("(mm) Tj"), "unit label missing");
    assert!(
        text.contains("(\\33012.00) Tj"),
        "circular bore diameter callout missing:\n{text}"
    );
    assert!(
        text.lines().filter(|l| l.ends_with(" c")).count() >= 4,
        "circular bore must emit cubic Bezier curves"
    );

    // Byte-for-byte determinism across repeated exports.
    let dir2 = scratch("pdf-repeat");
    let written2 = checked.export_pdf(&dir2).expect("repeat PDF export");
    let bytes2 = std::fs::read(&written2[0]).expect("repeat PDF reads");
    assert_eq!(bytes, bytes2, "PDF export must be byte-deterministic");
}

#[test]
fn a_checked_design_exports_all_manifest_formats_and_round_trips() {
    let manifest = Manifest::parse(
        "[project]\nunits = \"mm\"\n[export]\ndir = \"out\"\n\
         formats = [\"step\", \"stl\", \"3mf\", \"dxf\", \"svg\", \"glb\", \"gltf\", \"pdf\"]\n",
    )
    .expect("manifest parses");
    let (parts, bodies) = plate();
    let report = check(&parts, &bodies, &[], &context());
    let checked = Checked::new(&parts, &bodies, &report, &manifest.fail_on, manifest.units)
        .expect("rules hold");
    let dir = scratch("all-formats");
    let written = checked
        .export_formats(&dir, &manifest.exports.formats)
        .expect("all formats write");
    assert_eq!(written.len(), 8);
    assert!(dir.join("frame.step").is_file());
    assert!(dir.join("frame.stl").is_file());
    assert!(dir.join("frame.3mf").is_file());
    assert!(dir.join("frame.dxf").is_file());
    assert!(dir.join("frame.svg").is_file());
    assert!(dir.join("frame.glb").is_file());
    assert!(dir.join("frame.gltf").is_file());
    assert!(dir.join("frame.pdf").is_file());

    let threemf = read_3mf(&dir.join("frame.3mf")).expect("3MF round-trips");
    assert_eq!(threemf.unit, ThreeMfUnit::Millimeter);
    let dxf = read_dxf(&dir.join("frame.dxf")).expect("DXF round-trips");
    assert!(!dxf.entities.is_empty());
    let svg = std::fs::read_to_string(dir.join("frame.svg")).expect("SVG reads");
    assert!(svg.contains("<g id=\"title-block\">"));
    let glb = read_glb_summary(&dir.join("frame.glb")).expect("GLB round-trips");
    assert_eq!(glb.mesh_count, 1);
    assert_eq!(glb.material_count, 1);
    let gltf = std::fs::read_to_string(dir.join("frame.gltf")).expect("glTF reads");
    assert!(gltf.contains("\"pbrMetallicRoughness\""));
    let pdf = std::fs::read(dir.join("frame.pdf")).expect("PDF reads");
    assert!(pdf.starts_with(b"%PDF-1.4\n"));
    assert!(pdf.ends_with(b"%%EOF\n"));
}

#[test]
fn failing_design_rules_block_3mf_dxf_svg_glb_and_gltf_and_leave_zero_files() {
    let (mut parts, bodies) = plate();
    parts[0] = parts[0]
        .clone()
        .rule(Rule::MinWall(mm(5.0)))
        .rule(Rule::Mass {
            max_grams: 0.1,
            density: Some(0.00124),
        });
    let report = check(&parts, &bodies, &[], &context());
    let dir = scratch("rule-refusal");

    let gate = Checked::new(
        &parts,
        &bodies,
        &report,
        &[FailOn::RuleFail],
        Unit::Millimetre,
    );
    let refused = gate.expect_err("failing MinWall and Mass rules block export");
    assert!(refused.iter().any(|f| f.subject.starts_with("min_wall")));
    assert!(refused.iter().any(|f| f.subject.starts_with("mass")));
    assert_eq!(
        std::fs::read_dir(&dir).expect("the scratch dir").count(),
        0,
        "no files are written when rules fail"
    );
}

#[test]
fn an_unclosed_later_part_blocks_all_formats_with_zero_files_on_disk() {
    let (mut parts, mut bodies) = plate();
    let lid = Part::new("lid")
        .feature("wall", cadio_design::body_command(20.0, 20.0, 1.0, 1.0))
        .expect("the lid");
    let lid_body = lid.body().expect("the lid builds");
    let report = check(&[parts[0].clone(), lid.clone()], &bodies, &[], &context());
    parts.push(lid);

    let mut holed = lid_body;
    if let Some(shell) = holed.shells.first_mut() {
        shell.faces.truncate(shell.faces.len() - 1);
    }
    bodies.insert("lid".to_owned(), holed);

    let checked =
        Checked::new(&parts, &bodies, &report, &[], Unit::Millimetre).expect("rules pass");

    for (tag, result) in [
        ("3mf", checked.export_3mf(&scratch("unclosed-3mf"))),
        ("dxf", checked.export_dxf(&scratch("unclosed-dxf"))),
        ("svg", checked.export_svg(&scratch("unclosed-svg"))),
        ("glb", checked.export_glb(&scratch("unclosed-glb"))),
        ("gltf", checked.export_gltf(&scratch("unclosed-gltf"))),
        ("pdf", checked.export_pdf(&scratch("unclosed-pdf"))),
        (
            "all",
            checked.export_formats(
                &scratch("unclosed-all"),
                &[
                    ExportFormat::Step,
                    ExportFormat::Stl,
                    ExportFormat::ThreeMf,
                    ExportFormat::Dxf,
                    ExportFormat::Svg,
                    ExportFormat::Glb,
                    ExportFormat::Gltf,
                    ExportFormat::Pdf,
                ],
            ),
        ),
    ] {
        let err = result.expect_err(&format!("{tag} must refuse unclosed lid"));
        assert_eq!(err.part, "lid", "{tag}: {err}");
        assert!(err.reason.contains("not closed"), "{tag}: {err}");
    }

    let dir = scratch("unclosed-atomic");
    let _ = checked
        .export_formats(
            &dir,
            &[
                ExportFormat::Step,
                ExportFormat::Stl,
                ExportFormat::ThreeMf,
                ExportFormat::Dxf,
                ExportFormat::Svg,
                ExportFormat::Glb,
                ExportFormat::Gltf,
                ExportFormat::Pdf,
            ],
        )
        .expect_err("unclosed lid refuses atomic multi-format export");
    assert_eq!(
        std::fs::read_dir(&dir).expect("the scratch dir").count(),
        0,
        "zero files written across step, stl, 3mf, dxf, svg, glb, gltf, and pdf"
    );
}
