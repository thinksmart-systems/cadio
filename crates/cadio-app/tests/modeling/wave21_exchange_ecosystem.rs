//! Wave 21 Exchange Ecosystem desktop shell integration tests:
//! 1. Reviewed closed-schema `.off_tile()` commands `doc.export_gltf`, `doc.import_dxf`, and
//!    `doc.import_svg` alongside `the_scoped_commands_are_the_reviewed_ones` and channel path policy.
//! 2. `doc.export_gltf` (`.glb` default, `.gltf` extension & explicit `binary`, assembly
//!    `OccurrencePlacement` + unit scaling to metres, and unclosed mesh refusal leaving zero files).
//! 3. `doc.import_dxf` (closed outer + nested hole + multi-contour extrusion, `$INSUNITS`, custom
//!    plane, 1-step atomic undo/redo, and open-contour refusal with zero mutation).
//! 4. `doc.import_svg` (`<path>` + `<rect>`, Y-flip & physical mm scaling, 1-step atomic undo/redo,
//!    and open-contour refusal with zero mutation).
//! 5. Enriched `doc.import_step` Stage 3 diagnostics (`part_name`, `color_rgb`, `closed`,
//!    `open_edges`, `warnings`) while preserving backwards-compatible `FeatureInfo` fields.

use std::collections::BTreeSet;
use std::f64::consts::PI;
use std::path::PathBuf;

use cadio_app::agent::policy::{path_properties, scoped_commands};
use cadio_app::agent::{Host, Request};
use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin};
use cadio_exchange::{read_glb_summary, step_text};
use cadio_kernel::{Limit, extrude};
use cadio_model::{Profile, Tolerance, Unit};
use serde_json::{Value, json};

struct TempDirGuard {
    dir: PathBuf,
}

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("cadio-wave21-{tag}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn write_open_shell_step(path: &std::path::Path) {
    let box_ = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    let mut text = step_text(&box_, Unit::Millimetre).expect("step text");
    let shell_line = text
        .lines()
        .find(|line| line.contains("=CLOSED_SHELL("))
        .expect("closed shell")
        .to_owned();
    let prefix = shell_line.split("(#").next().unwrap();
    let refs_raw = shell_line
        .split("(#")
        .nth(1)
        .unwrap()
        .split(')')
        .next()
        .unwrap();
    let refs: Vec<&str> = refs_raw.split(',').collect();
    assert_eq!(refs.len(), 6);
    let open_shell_line = format!("{prefix}(#{five}));", five = refs[..5].join(","));
    text = text.replace(&shell_line, &open_shell_line);
    std::fs::write(path, &text).expect("write open STEP");
}

#[test]
fn wave21_scoped_commands_schemas_and_channel_path_policy() {
    let tmp = TempDirGuard::new("policy");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let scoped = scoped_commands(&registry);

    for id in ["doc.export_gltf", "doc.import_dxf", "doc.import_svg"] {
        let cmd = registry
            .get(id)
            .unwrap_or_else(|| panic!("missing command `{id}`"));
        assert!(!cmd.on_tile, "`{id}` must be .off_tile()");
        assert!(cmd.records, "`{id}` must be .recorded()");
        assert!(scoped.contains(id), "`{id}` must appear in scoped_commands");
        let pschema = cmd.params_schema();
        assert_eq!(pschema["type"], json!("object"));
        assert_eq!(
            pschema["additionalProperties"],
            json!(false),
            "`{id}` params schema must be closed: {pschema}"
        );
        assert!(
            path_properties(&pschema).contains("path"),
            "`{id}` must mark `path` as format=path: {pschema}"
        );
        let rschema = cmd.result_schema();
        assert_eq!(
            rschema["additionalProperties"],
            json!(false),
            "`{id}` result schema must be closed: {rschema}"
        );
    }

    let step_cmd = registry
        .get("doc.import_step")
        .expect("doc.import_step registered");
    assert_eq!(
        step_cmd.result_schema()["additionalProperties"],
        json!(false),
        "`doc.import_step` result schema must be closed"
    );

    let reviewed: BTreeSet<String> = [
        "doc.save",
        "doc.open",
        "doc.recover",
        "doc.compare",
        "doc.patch",
        "doc.apply_patch",
        "doc.export_stl",
        "doc.export_step",
        "doc.export_3mf",
        "doc.export_drawing_sheet",
        "doc.export_dxf",
        "doc.export_flat_pattern_dxf",
        "doc.export_svg",
        "doc.export_pdf",
        "doc.export_gltf",
        "doc.export_gcode",
        "doc.import_step",
        "doc.import_assembly",
        "doc.import_subassembly",
        "doc.import_drawing",
        "doc.import_dxf",
        "doc.import_svg",
        "doc.register_custom_feature",
        "design.open",
        "design.add",
        "design.append",
        "design.edit",
        "design.rename",
        "observe.review_sheet",
        "view.material",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(scoped, reviewed);

    let mut session = Session::new();
    let ui = UiSnapshot::default();
    for id in ["doc.export_gltf", "doc.import_dxf", "doc.import_svg"] {
        let err = registry
            .call(id, json!({ "unexpected": true }), &mut session, &ui)
            .expect_err("unknown field must refuse");
        assert!(
            err.to_string().contains("unknown parameter"),
            "unexpected refusal for `{id}`: {err}"
        );
    }

    // Channel Host enforces allow_paths on all new path-taking commands.
    let mut host = Host::new();
    host.call(Request {
        id: "doc.create_body".to_owned(),
        params: json!({ "width": 10.0, "height": 5.0, "below": 2.0, "above": 2.0 }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    let disallowed = tmp.path("blocked.glb");
    for (id, params) in [
        (
            "doc.export_gltf",
            json!({ "path": disallowed.display().to_string() }),
        ),
        (
            "doc.import_dxf",
            json!({ "path": tmp.path("missing.dxf").display().to_string() }),
        ),
        (
            "doc.import_svg",
            json!({ "path": tmp.path("missing.svg").display().to_string() }),
        ),
    ] {
        let resp = host.call(Request {
            id: id.to_owned(),
            params,
            token: String::new(),
            if_revision: None,
            allow_paths: Vec::new(),
        });
        assert!(!resp.ok, "`{id}` without allow_paths must refuse");
        assert!(!disallowed.exists(), "refused `{id}` must not write files");
    }
}

#[test]
fn wave21_export_gltf_glb_and_json_assembly_and_refusals() {
    let tmp = TempDirGuard::new("gltf");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session.set_units(Unit::Inch);

    let plate = registry
        .call(
            "doc.create_body",
            json!({ "width": 4.0, "height": 2.0, "below": 0.5, "above": 0.5 }),
            &mut session,
            &ui,
        )
        .expect("plate");
    let plate_id = plate.result["id"].as_str().unwrap().to_owned();

    registry
        .call(
            "doc.set_hidden",
            json!({ "id": plate_id, "hidden": true }),
            &mut session,
            &ui,
        )
        .expect("hide definition");

    registry
        .call(
            "doc.occurrence",
            json!({
                "definition": plate_id,
                "x": 10.0,
                "y": 0.0,
                "z": 0.0,
                "spin": 90.0,
                "tilt": 0.0,
                "roll": 0.0
            }),
            &mut session,
            &ui,
        )
        .expect("occ 1");
    registry
        .call(
            "doc.occurrence",
            json!({
                "definition": plate_id,
                "x": -5.0,
                "y": 2.0,
                "z": 1.0,
                "spin": 0.0,
                "tilt": 0.0,
                "roll": 0.0
            }),
            &mut session,
            &ui,
        )
        .expect("occ 2");

    // 1. Default binary `.glb` export.
    let glb_path = tmp.path("assembly.glb");
    let glb_res = registry
        .call(
            "doc.export_gltf",
            json!({ "path": glb_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("export glb")
        .result;
    assert_eq!(glb_res["format"], json!("glb"));
    assert_eq!(glb_res["objects"], json!(1));
    assert_eq!(glb_res["triangles"], json!(12));
    let glb_bytes = glb_res["bytes"].as_u64().expect("bytes") as usize;
    assert_eq!(
        std::fs::metadata(&glb_path).unwrap().len() as usize,
        glb_bytes
    );

    let summary = read_glb_summary(&glb_path).expect("read glb summary");
    assert_eq!(summary.mesh_count, 1);
    assert_eq!(summary.node_count, 2);
    assert_eq!(summary.material_count, 1);
    assert_eq!(summary.triangle_count, 12);
    assert_eq!(summary.byte_length, glb_bytes);
    // Combined transformed scene bounds in metres:
    // occ1 at (10,0,0) spin 90° -> [9..11, -2..2, -0.5..0.5] in;
    // occ2 at (-5,2,1) spin 0°  -> [-7..-3, 1..3, 0.5..1.5] in.
    assert!(
        (summary.bounds_min[0] - (-0.1778)).abs() < 1e-4,
        "{summary:?}"
    );
    assert!(
        (summary.bounds_min[1] - (-0.0508)).abs() < 1e-4,
        "{summary:?}"
    );
    assert!(
        (summary.bounds_min[2] - (-0.0127)).abs() < 1e-4,
        "{summary:?}"
    );
    assert!((summary.bounds_max[0] - 0.2794).abs() < 1e-4, "{summary:?}");
    assert!((summary.bounds_max[1] - 0.0762).abs() < 1e-4, "{summary:?}");
    assert!((summary.bounds_max[2] - 0.0381).abs() < 1e-4, "{summary:?}");

    // 2. JSON `.gltf` inferred from `.gltf` extension + single occurrence target.
    let gltf_path = tmp.path("single.gltf");
    let gltf_res = registry
        .call(
            "doc.export_gltf",
            json!({ "id": "f2", "path": gltf_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("export gltf")
        .result;
    assert_eq!(gltf_res["format"], json!("gltf"));
    assert_eq!(gltf_res["objects"], json!(1));
    assert_eq!(gltf_res["triangles"], json!(12));
    let gltf_text = std::fs::read_to_string(&gltf_path).expect("read gltf json");
    let gltf_json: Value = serde_json::from_str(&gltf_text).expect("valid gltf json");
    assert_eq!(gltf_json["asset"]["version"], json!("2.0"));
    assert_eq!(gltf_json["nodes"].as_array().unwrap().len(), 1);
    assert!(
        gltf_json["buffers"][0]["uri"]
            .as_str()
            .is_some_and(|u| u.starts_with("data:application/octet-stream;base64,"))
    );

    // 3. Explicit `binary: Some(false)` even with custom path extension.
    let explicit_json_path = tmp.path("explicit.json");
    let explicit_res = registry
        .call(
            "doc.export_gltf",
            json!({ "path": explicit_json_path.display().to_string(), "binary": false }),
            &mut session,
            &ui,
        )
        .expect("explicit json gltf")
        .result;
    assert_eq!(explicit_res["format"], json!("gltf"));
    assert!(
        serde_json::from_str::<Value>(&std::fs::read_to_string(&explicit_json_path).unwrap())
            .is_ok()
    );

    // 4. Unclosed mesh (an imported open-shell STEP sheet) must refuse without writing any file.
    let mut open_session = Session::new();
    let open_step_path = tmp.path("open_for_gltf.step");
    write_open_shell_step(&open_step_path);
    let imported_open = registry
        .call(
            "doc.import_step",
            json!({ "path": open_step_path.display().to_string() }),
            &mut open_session,
            &ui,
        )
        .expect("import open STEP sheet")
        .result;
    assert_eq!(imported_open["closed"], json!(false));

    let refused_path = tmp.path("unclosed.glb");
    let err = registry
        .call(
            "doc.export_gltf",
            json!({ "path": refused_path.display().to_string() }),
            &mut open_session,
            &ui,
        )
        .expect_err("unclosed mesh must refuse");
    assert!(
        err.to_string().contains("not closed"),
        "unexpected refusal: {err}"
    );
    assert!(
        !refused_path.exists(),
        "refused glTF export must leave zero files on disk"
    );
}

#[test]
fn wave21_import_dxf_extrusions_holes_undo_redo_and_open_refusal() {
    let tmp = TempDirGuard::new("dxf");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // DXF in cm ($INSUNITS = 5) imported into mm document:
    // Outer 2cm x 1cm rectangle (20mm x 10mm) + inner r=0.2cm circle hole (r=2mm)
    // + second 0.4cm x 0.4cm square (4mm x 4mm).
    let dxf_path = tmp.path("plate_and_tab.dxf");
    let dxf_content = "\
0
SECTION
2
HEADER
9
$INSUNITS
70
5
0
ENDSEC
0
SECTION
2
ENTITIES
0
LWPOLYLINE
8
PROFILE
90
4
70
1
10
0.0
20
0.0
10
2.0
20
0.0
10
2.0
20
1.0
10
0.0
20
1.0
0
CIRCLE
8
PROFILE
10
1.0
20
0.5
40
0.2
0
LINE
8
PROFILE
10
3.0
20
0.0
11
3.4
21
0.0
0
LINE
8
PROFILE
10
3.4
20
0.0
11
3.4
21
0.4
0
LINE
8
PROFILE
10
3.4
20
0.4
11
3.0
21
0.4
0
LINE
8
PROFILE
10
3.0
20
0.4
11
3.0
21
0.0
0
ENDSEC
0
EOF
";
    std::fs::write(&dxf_path, dxf_content).expect("write dxf");

    let rev_before = session.revision();
    let undo_before = session.undo_depth();
    let res = registry
        .call(
            "doc.import_dxf",
            json!({
                "path": dxf_path.display().to_string(),
                "below": 3.0,
                "above": 7.0,
                "plane": "xz",
                "name": "Bracket"
            }),
            &mut session,
            &ui,
        )
        .expect("import dxf")
        .result;
    assert_eq!(res["profiles"], json!(2));
    assert_eq!(res["unit"], json!("mm"));
    let ids = res["ids"].as_array().expect("ids array");
    assert_eq!(ids.len(), 2);
    assert_eq!(session.features().len(), 2);
    assert_eq!(session.undo_depth(), undo_before + 1);
    assert_eq!(session.revision(), rev_before + 1);

    let vol0 = session.features()[0].volume().expect("vol0");
    let vol1 = session.features()[1].volume().expect("vol1");
    let expected_plate = (200.0 - PI * 4.0) * 10.0;
    let expected_tab = 16.0 * 10.0;
    assert!(
        (vol0 - expected_plate).abs() < 1e-3,
        "expected {expected_plate}, got {vol0}"
    );
    assert!(
        (vol1 - expected_tab).abs() < 1e-3,
        "expected {expected_tab}, got {vol1}"
    );

    // 1 atomic undo step removes both extruded features; 1 redo restores both.
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo dxf");
    assert_eq!(session.features().len(), 0);
    registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .expect("redo dxf");
    assert_eq!(session.features().len(), 2);

    // Open-contour DXF refuses without mutating document.
    let open_dxf = tmp.path("open.dxf");
    std::fs::write(
        &open_dxf,
        "0\nSECTION\n2\nENTITIES\n0\nLINE\n8\nPROFILE\n10\n0\n20\n0\n11\n10\n21\n0\n0\nENDSEC\n0\nEOF\n",
    )
    .expect("write open dxf");
    let rev_snap = session.revision();
    let undo_snap = session.undo_depth();
    let feat_snap = session.features().len();
    registry
        .call(
            "doc.import_dxf",
            json!({ "path": open_dxf.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect_err("open DXF must refuse");
    assert_eq!(session.revision(), rev_snap);
    assert_eq!(session.undo_depth(), undo_snap);
    assert_eq!(session.features().len(), feat_snap);
}

#[test]
fn wave21_import_svg_paths_rects_single_undo_and_open_refusal() {
    let tmp = TempDirGuard::new("svg");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    let svg_path = tmp.path("profiles.svg");
    let svg_content = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20">
  <path d="M 0 0 L 20 0 L 20 10 L 0 10 Z" />
  <rect x="24" y="2" width="6" height="8" />
</svg>"#;
    std::fs::write(&svg_path, svg_content).expect("write svg");

    let undo_before = session.undo_depth();
    let res = registry
        .call(
            "doc.import_svg",
            json!({
                "path": svg_path.display().to_string(),
                "below": 2.0,
                "above": 3.0
            }),
            &mut session,
            &ui,
        )
        .expect("import svg")
        .result;
    assert_eq!(res["profiles"], json!(2));
    assert_eq!(res["unit"], json!("mm"));
    assert_eq!(res["ids"].as_array().unwrap().len(), 2);
    assert_eq!(session.features().len(), 2);
    assert_eq!(session.undo_depth(), undo_before + 1);

    let vol0 = session.features()[0].volume().expect("svg vol0");
    let vol1 = session.features()[1].volume().expect("svg vol1");
    assert!((vol0 - 1000.0).abs() < 1e-4, "20x10x5 = {vol0}");
    assert!((vol1 - 240.0).abs() < 1e-4, "6x8x5 = {vol1}");

    // 1 atomic undo step removes both SVG profiles.
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo svg");
    assert_eq!(session.features().len(), 0);
    registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .expect("redo svg");
    assert_eq!(session.features().len(), 2);

    // Open SVG path refuses without mutating session.
    let open_svg = tmp.path("open.svg");
    std::fs::write(
        &open_svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="20mm" viewBox="0 0 20 20"><path d="M 0 0 L 10 0 L 10 10" /></svg>"#,
    )
    .expect("write open svg");
    let rev_snap = session.revision();
    let feat_snap = session.features().len();
    registry
        .call(
            "doc.import_svg",
            json!({ "path": open_svg.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect_err("open SVG must refuse");
    assert_eq!(session.revision(), rev_snap);
    assert_eq!(session.features().len(), feat_snap);
}

#[test]
fn wave21_import_step_diagnostics_metadata_color_and_open_shell() {
    let tmp = TempDirGuard::new("step");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. Styled STEP part carrying PRODUCT name and CAx-IF COLOUR_RGB.
    let box_ = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    let styled_path = tmp.path("styled_part.step");
    let part = step_text(&box_, Unit::Millimetre).unwrap().replace(
        "PRODUCT('part','part'",
        "PRODUCT('housing','housing_bracket'",
    );
    let solid = part
        .lines()
        .find_map(|line| line.split_once("=MANIFOLD_SOLID_BREP(").map(|(id, _)| id))
        .unwrap();
    let styles = format!(
        "#9001=COLOUR_RGB('',0.25,0.5,0.75);
#9002=FILL_AREA_STYLE_COLOUR('',#9001);
#9003=FILL_AREA_STYLE('',(#9002));
#9004=SURFACE_STYLE_FILL_AREA(#9003);
#9005=SURFACE_SIDE_STYLE('',(#9004));
#9006=SURFACE_STYLE_USAGE(.BOTH.,#9005);
#9007=PRESENTATION_STYLE_ASSIGNMENT((#9006));
#9008=STYLED_ITEM('',(#9007),{solid});
ENDSEC;
END-ISO"
    );
    std::fs::write(&styled_path, part.replace("ENDSEC;\nEND-ISO", &styles)).unwrap();

    let imported = registry
        .call(
            "doc.import_step",
            json!({ "path": styled_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("import styled STEP")
        .result;
    assert_eq!(imported["faces"], json!(6));
    assert!((imported["volume"].as_f64().unwrap() - 2000.0).abs() < 1e-6);
    assert_eq!(imported["part_name"], json!("housing_bracket"));
    assert_eq!(imported["color_rgb"], json!([0.25, 0.5, 0.75]));
    assert_eq!(imported["closed"], json!(true));
    assert_eq!(imported["open_edges"], json!(0));
    assert_eq!(imported["warnings"], json!([]));

    // 2. Open shell STEP file reports open_edges & warnings without silent healing.
    let open_step_path = tmp.path("open_shell.step");
    write_open_shell_step(&open_step_path);
    let open_res = registry
        .call(
            "doc.import_step",
            json!({ "path": open_step_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("import open STEP with report")
        .result;
    assert_eq!(open_res["closed"], json!(false));
    assert_eq!(open_res["open_edges"], json!(4));
    assert!(
        !open_res["warnings"].as_array().unwrap().is_empty(),
        "open shell must emit warnings: {open_res}"
    );
}
