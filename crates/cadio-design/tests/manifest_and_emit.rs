//! The project file, and the program a project emits.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_design::{ExportFormat, Manifest, Part, emit, manifest_template};
use cadio_model::Unit;

const PROJECT: &str = "\
# e-reader
[project]
name   = \"ereader\"
units  = \"mm\"
kernel = \"cadio-kernel 0.4.1\"

[design]
crate  = \".\"
entry  = [\"back_cover\", \"frame\"]

[check]
tolerance = \"1e-6\"
fail_on   = [\"rule_fail\", \"unallowed_refusal\"]

[export]
dir = \"out\"
";

fn body(width: f64) -> cadio_model::commands::Command {
    cadio_model::commands::Command::CreateBody(cadio_model::commands::CreateBodyParams {
        width,
        ..Default::default()
    })
}

#[test]
fn a_project_names_its_inputs_its_policy_and_its_exports() {
    let manifest = Manifest::parse(PROJECT).expect("a readable project");
    assert_eq!(manifest.name, "ereader");
    assert_eq!(manifest.units, Unit::Millimetre);
    assert_eq!(manifest.kernel, "cadio-kernel 0.4.1");
    assert_eq!(manifest.entries, vec!["back_cover", "frame"]);
    assert_eq!(manifest.tolerance, 1e-6);
    assert_eq!(manifest.fail_on.len(), 2);
    assert_eq!(manifest.exports.dir.as_deref(), Some("out"));
}

#[test]
fn the_template_reads_back_as_a_project() {
    let manifest = Manifest::parse(&manifest_template("ereader")).expect("the template parses");
    assert_eq!(manifest.name, "ereader");
    assert_eq!(manifest.entries, vec!["frame"]);
}

#[test]
fn an_unknown_key_is_refused_with_its_line() {
    let text = "[project]\nunits = \"mm\"\nwall = \"1.2\"\n";
    let error = Manifest::parse(text).expect_err("an unknown key");
    assert_eq!(error.line, 3);
    assert!(
        error
            .to_string()
            .contains("`wall` is not a key of [project]")
    );
}

#[test]
fn a_project_declares_the_unit_every_length_is_recorded_in() {
    let error = Manifest::parse("[project]\nname = \"a\"\n").expect_err("no units");
    assert!(error.to_string().contains("declares `units`"), "{error}");
}

#[test]
fn a_value_outside_the_list_is_refused_by_name() {
    let text = "[project]\nunits = \"mm\"\n[check]\nfail_on = [\"everything\"]\n";
    let error = Manifest::parse(text).expect_err("an unknown policy");
    assert!(
        error.to_string().contains("`everything` is not a policy"),
        "{error}"
    );
}

#[test]
fn two_parts_emit_one_program_with_their_identities() {
    let manifest = Manifest::parse("[project]\nunits = \"mm\"\n").expect("a project");
    let frame = Part::new("frame")
        .feature("wall", body(120.0))
        .expect("the wall");
    let back = Part::new("back_cover")
        .feature("wall", body(120.0))
        .expect("the wall");
    let document = emit(&[frame, back], &manifest);
    let ids: Vec<&str> = document.program.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, vec!["frame/wall", "back_cover/wall"]);
    assert_eq!(document.units, Unit::Millimetre);
    assert!(
        document
            .to_text()
            .contains("+ back_cover/wall doc.create_body")
    );
}

#[test]
fn an_interference_policy_is_a_word_the_project_file_states() {
    let manifest =
        Manifest::parse("[project]\nunits = \"mm\"\n[check]\nfail_on = [\"interference\"]\n")
            .expect("a project");
    assert_eq!(manifest.fail_on, vec![cadio_design::FailOn::Interference]);
}

#[test]
fn export_formats_default_safely_and_parse_step_stl_3mf_dxf_svg() {
    let default_manifest = Manifest::parse("[project]\nunits = \"mm\"\n[export]\ndir = \"out\"\n")
        .expect("a project without formats");
    assert_eq!(
        default_manifest.exports.formats,
        vec![ExportFormat::Stl, ExportFormat::Step]
    );

    let all_manifest = Manifest::parse(
        "[project]\nunits = \"mm\"\n[export]\ndir = \"out\"\n\
         formats = [\"step\", \"stl\", \"3mf\", \"dxf\", \"svg\", \"glb\", \"gltf\", \"pdf\"]\n",
    )
    .expect("all export formats");
    assert_eq!(
        all_manifest.exports.formats,
        vec![
            ExportFormat::Step,
            ExportFormat::Stl,
            ExportFormat::ThreeMf,
            ExportFormat::Dxf,
            ExportFormat::Svg,
            ExportFormat::Glb,
            ExportFormat::Gltf,
            ExportFormat::Pdf,
        ]
    );
    assert_eq!(ExportFormat::Glb.as_str(), "glb");
    assert_eq!(ExportFormat::Gltf.as_str(), "gltf");
    assert_eq!(ExportFormat::Pdf.as_str(), "pdf");
    assert_eq!(ExportFormat::Glb.to_string(), "glb");
    assert_eq!(ExportFormat::Gltf.to_string(), "gltf");
    assert_eq!(ExportFormat::Pdf.to_string(), "pdf");

    let mfg_manifest = Manifest::parse(
        "[project]\nunits = \"mm\"\n[export]\ndir = \"out\"\n\
         formats = [\"3mf\", \"dxf\", \"svg\"]\n",
    )
    .expect("wave18 formats");
    assert_eq!(
        mfg_manifest.exports.formats,
        vec![ExportFormat::ThreeMf, ExportFormat::Dxf, ExportFormat::Svg]
    );

    let gltf_manifest = Manifest::parse(
        "[project]\nunits = \"mm\"\n[export]\ndir = \"out\"\n\
         formats = [\"glb\", \"gltf\"]\n",
    )
    .expect("wave21 gltf formats");
    assert_eq!(
        gltf_manifest.exports.formats,
        vec![ExportFormat::Glb, ExportFormat::Gltf]
    );

    let pdf_manifest = Manifest::parse(
        "[project]\nunits = \"mm\"\n[export]\ndir = \"out\"\n\
         formats = [\"pdf\"]\n",
    )
    .expect("wave22 pdf format");
    assert_eq!(pdf_manifest.exports.formats, vec![ExportFormat::Pdf]);

    let empty_manifest =
        Manifest::parse("[project]\nunits = \"mm\"\n[export]\ndir = \"out\"\nformats = []\n")
            .expect("empty formats");
    assert!(empty_manifest.exports.formats.is_empty());
}

#[test]
fn an_unknown_export_format_is_refused_with_its_line() {
    let text = "[project]\nunits = \"mm\"\n[export]\ndir = \"out\"\nformats = [\"3mf\", \"obj\"]\n";
    let error = Manifest::parse(text).expect_err("an unknown export format");
    assert_eq!(error.line, 5);
    assert!(
        error.to_string().contains("`obj` is not an export format"),
        "{error}"
    );
    assert!(
        error
            .to_string()
            .contains("step, stl, 3mf, dxf, svg, glb, gltf or pdf"),
        "{error}"
    );
}
