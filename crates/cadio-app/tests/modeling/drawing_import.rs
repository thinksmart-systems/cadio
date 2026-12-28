//! End-to-end session & agent path-scoping tests for Wave 4 Track 4C 2D Drawing Import
//! (`doc.import_drawing`): DXF R12/R2010 and SVG 1.1 import into neutral `DrawingSheet`,
//! explicit unmapped-entity reporting, atomic undo/redo, `.dwg` upfront refusal, and
//! allowed-path enforcement.

use cadio_app::agent::{Host, Request};
use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin};
use serde_json::json;

use crate::support::TempDirGuard;

const SAMPLE_DXF_SHEET: &str = "\
0
SECTION
2
HEADER
9
$ACADVER
1
AC1009
9
$INSUNITS
70
4
0
ENDSEC
0
SECTION
2
TABLES
0
TABLE
2
LAYER
0
LAYER
2
VISIBLE
70
0
62
7
6
CONTINUOUS
0
LAYER
2
HIDDEN
70
0
62
8
6
DASHED
0
ENDTAB
0
ENDSEC
0
SECTION
2
ENTITIES
0
LINE
8
VISIBLE
10
0.0
20
0.0
11
60.0
21
0.0
0
LINE
8
HIDDEN
6
DASHED
10
5.0
20
10.0
11
55.0
21
10.0
0
CIRCLE
8
VISIBLE
10
30.0
20
15.0
40
5.0
0
DIMENSION
8
DIMENSIONS
10
0.0
20
0.0
11
30.0
21
-5.0
13
0.0
23
0.0
14
60.0
24
0.0
42
60.0
1
60.00
0
INSERT
8
TITLE
2
TITLE_BLOCK
66
1
10
0.0
20
0.0
0
ATTRIB
8
TITLE
2
PART_NUMBER
1
PN-W4C-2D
0
ATTRIB
8
TITLE
2
REVISION
1
B
0
SEQEND
0
TEXT
8
NOTES
10
12.0
20
28.0
40
3.5
1
DEBURR ALL EDGES
0
MTEXT
8
NOTES
10
12.0
20
22.0
40
3.5
1
FINISH: CLEAR ANODIZE
0
3DSOLID
8
MODEL
1
SOLID_BODY_PAYLOAD
0
ENDSEC
0
EOF
";

const SAMPLE_SVG_SHEET: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="210mm" height="148mm" viewBox="0 0 210 148">
  <title>Imported SVG Bracket</title>
  <g id="outline" data-layer="VISIBLE">
    <rect x="10" y="10" width="90" height="40" />
    <path d="M 10 80 C 30 60 60 60 80 80" />
    <text x="15" y="110" font-size="3.5">BREAK SHARP CORNERS</text>
  </g>
  <g id="tb" data-titleblock="true">
    <text x="150" y="130" data-field="part_number">SVG-400</text>
  </g>
  <foreignObject x="0" y="0" width="10" height="10"><div/></foreignObject>
</svg>
"#;

#[test]
fn import_drawing_dxf_and_svg_persists_sheet_reports_unmapped_and_supports_atomic_undo() {
    let tmp = TempDirGuard::new("wave4c_drawing_import");
    let dxf_path = tmp.path("bracket_r12.dxf");
    let svg_path = tmp.path("bracket_11.svg");
    let dwg_path = tmp.path("legacy.dwg");
    std::fs::write(&dxf_path, SAMPLE_DXF_SHEET).unwrap();
    std::fs::write(&svg_path, SAMPLE_SVG_SHEET).unwrap();
    std::fs::write(&dwg_path, b"AC1024\x00\x00\x00\x00binary").unwrap();

    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 1. Import DXF R12 drawing sheet.
    let dxf_out = registry
        .call(
            "doc.import_drawing",
            json!({
                "path": dxf_path.display().to_string(),
                "sheet_name": "legacy_dxf"
            }),
            &mut session,
            &ui,
        )
        .expect("import DXF drawing");
    assert_eq!(dxf_out.result["sheet"], json!("legacy_dxf"));
    assert_eq!(dxf_out.result["format"], json!("dxf_r12"));
    assert!(dxf_out.result["entity_count"].as_u64().unwrap() >= 3);
    assert_eq!(dxf_out.result["dimension_count"], json!(1));
    assert_eq!(
        dxf_out.result["title_block"]["drawing_number"],
        json!("PN-W4C-2D")
    );
    let unmapped = dxf_out.result["report"]["unmapped_entities"]
        .as_array()
        .unwrap();
    assert_eq!(unmapped.len(), 2);
    let unmapped_types: Vec<&str> = unmapped
        .iter()
        .filter_map(|u| u["entity_type"].as_str())
        .collect();
    assert!(unmapped_types.contains(&"INSERT"));
    assert!(unmapped_types.contains(&"3DSOLID"));
    assert!(session.drawing_sheets().contains_key("legacy_dxf"));

    // 2. Import SVG 1.1 drawing sheet.
    let svg_out = registry
        .call(
            "doc.import_drawing",
            json!({
                "path": svg_path.display().to_string(),
                "sheet_name": "legacy_svg"
            }),
            &mut session,
            &ui,
        )
        .expect("import SVG drawing");
    assert_eq!(svg_out.result["format"], json!("svg11"));
    assert_eq!(
        svg_out.result["title_block"]["drawing_number"],
        json!("SVG-400")
    );
    assert_eq!(
        svg_out.result["report"]["unmapped_entities"][0]["entity_type"],
        json!("<foreignObject>")
    );
    assert!(session.drawing_sheets().contains_key("legacy_svg"));

    // 3. Atomic undo removes legacy_svg, redo restores it.
    registry
        .call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo svg import");
    assert!(!session.drawing_sheets().contains_key("legacy_svg"));
    assert!(session.drawing_sheets().contains_key("legacy_dxf"));
    registry
        .call("doc.redo", json!({}), &mut session, &ui)
        .expect("redo svg import");
    assert!(session.drawing_sheets().contains_key("legacy_svg"));

    // 4. Upfront DWG refusal causes zero revision or undo mutation.
    let before = (session.revision(), session.undo_depth());
    let err = registry
        .call(
            "doc.import_drawing",
            json!({ "path": dwg_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect_err("DWG must be refused upfront");
    assert!(
        err.to_string().contains("DWG"),
        "expected DWG refusal message, got: {err}"
    );
    assert_eq!((session.revision(), session.undo_depth()), before);
}

#[test]
fn import_drawing_honors_agent_path_scoping_policy() {
    let allowed = TempDirGuard::new("wave4c_allowed");
    let denied = TempDirGuard::new("wave4c_denied");
    let ok_file = allowed.path("ok.dxf");
    let bad_file = denied.path("outside.dxf");
    std::fs::write(&ok_file, SAMPLE_DXF_SHEET).unwrap();
    std::fs::write(&bad_file, SAMPLE_DXF_SHEET).unwrap();

    let mut host = Host::new();
    let allow_paths = vec![allowed.path("").to_path_buf()];
    let denied_resp = host.call(Request {
        id: "doc.import_drawing".into(),
        params: json!({ "path": bad_file.display().to_string() }),
        token: String::new(),
        if_revision: None,
        allow_paths: allow_paths.clone(),
    });
    assert!(
        !denied_resp.ok,
        "doc.import_drawing outside allowed_paths must be denied by path-scoping policy"
    );

    let allowed_resp = host.call(Request {
        id: "doc.import_drawing".into(),
        params: json!({ "path": ok_file.display().to_string() }),
        token: String::new(),
        if_revision: None,
        allow_paths,
    });
    assert!(
        allowed_resp.ok,
        "doc.import_drawing inside allowed_paths must succeed: {:?}",
        allowed_resp.error
    );
}

#[test]
fn imported_dxf_and_svg_sheets_export_their_own_2d_geometry_not_3d_scene() {
    let tmp = TempDirGuard::new("wave4c_imported_sheet_export");
    let dxf_in = tmp.path("in_r12.dxf");
    let svg_in = tmp.path("in_11.svg");
    std::fs::write(&dxf_in, SAMPLE_DXF_SHEET).unwrap();
    std::fs::write(&svg_in, SAMPLE_SVG_SHEET).unwrap();

    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // Import into an EMPTY document (zero 3D bodies!) and verify export succeeds across SVG/DXF/PDF.
    registry
        .call(
            "doc.import_drawing",
            json!({
                "path": dxf_in.display().to_string(),
                "sheet_name": "legacy_dxf"
            }),
            &mut session,
            &ui,
        )
        .expect("import DXF into empty doc");
    registry
        .call(
            "doc.import_drawing",
            json!({
                "path": svg_in.display().to_string(),
                "sheet_name": "legacy_svg"
            }),
            &mut session,
            &ui,
        )
        .expect("import SVG into empty doc");

    let svg_empty_out = tmp.path("legacy_dxf_empty.svg");
    let dxf_empty_out = tmp.path("legacy_dxf_empty.dxf");
    let pdf_empty_out = tmp.path("legacy_dxf_empty.pdf");
    for path in [&svg_empty_out, &dxf_empty_out, &pdf_empty_out] {
        registry
            .call(
                "doc.export_drawing_sheet",
                json!({ "sheet": "legacy_dxf", "path": path.display().to_string() }),
                &mut session,
                &ui,
            )
            .expect("export imported DXF sheet without any 3D bodies");
    }

    let svg_before = std::fs::read_to_string(&svg_empty_out).unwrap();
    assert!(svg_before.contains("PN-W4C-2D"));
    assert!(
        svg_before.contains("DEBURR ALL EDGES") && svg_before.contains("FINISH: CLEAR ANODIZE"),
        "exported SVG must preserve imported DXF TEXT and MTEXT manufacturing notes"
    );
    assert!(
        svg_before.contains("<circle") || svg_before.contains("<line"),
        "exported SVG must contain imported 2D primitives"
    );
    assert!(
        svg_before.contains("stroke-dasharray"),
        "exported SVG must preserve imported HIDDEN dashed linetype"
    );
    let dxf_before = std::fs::read_to_string(&dxf_empty_out).unwrap();
    assert!(dxf_before.is_ascii());
    assert!(dxf_before.contains("CIRCLE"));
    assert!(
        dxf_before.contains("DEBURR ALL EDGES") && dxf_before.contains("FINISH: CLEAR ANODIZE"),
        "exported DXF must preserve imported DXF TEXT and MTEXT manufacturing notes"
    );
    let pdf_before = std::fs::read(&pdf_empty_out).unwrap();
    assert!(pdf_before.starts_with(b"%PDF-1.4\n"));
    let pdf_before_text = String::from_utf8_lossy(&pdf_before);
    assert!(
        pdf_before_text.contains("DEBURR ALL EDGES"),
        "exported PDF must preserve imported DXF text notes"
    );

    // Now add an unrelated 180x150x80 mm 3D box to the session and re-export the imported sheets:
    // exported bytes must remain identical with zero 3D scene leakage.
    registry
        .call(
            "doc.create_body",
            json!({ "width": 180.0, "height": 150.0, "below": 40.0, "above": 40.0 }),
            &mut session,
            &ui,
        )
        .expect("create unrelated 3D box");

    let svg_after_path = tmp.path("legacy_dxf_with_3d.svg");
    registry
        .call(
            "doc.export_drawing_sheet",
            json!({ "sheet": "legacy_dxf", "path": svg_after_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("re-export imported DXF sheet with 3D box present");
    let svg_after = std::fs::read_to_string(&svg_after_path).unwrap();
    assert_eq!(
        svg_before, svg_after,
        "exporting an imported 2D sheet must not leak unrelated 3D scene geometry"
    );

    let svg_sheet_out = tmp.path("legacy_svg_out.svg");
    registry
        .call(
            "doc.export_drawing_sheet",
            json!({ "sheet": "legacy_svg", "path": svg_sheet_out.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("export imported SVG sheet");
    let svg_sheet_text = std::fs::read_to_string(&svg_sheet_out).unwrap();
    assert!(svg_sheet_text.contains("SVG-400"));
    assert!(svg_sheet_text.contains("Imported SVG Bracket"));
    assert!(
        svg_sheet_text.contains("BREAK SHARP CORNERS"),
        "exported SVG sheet must preserve ordinary imported SVG <text> notes"
    );
}

#[test]
fn imported_drawing_export_honors_dxf_and_svg_layer_visibility_and_frozen_flags() {
    let tmp = TempDirGuard::new("wave4c_imported_layer_visibility");
    let dxf_vis = "\
0
SECTION
2
HEADER
9
$ACADVER
1
AC1009
9
$INSUNITS
70
4
0
ENDSEC
0
SECTION
2
TABLES
0
TABLE
2
LAYER
0
LAYER
2
VISIBLE
70
0
62
7
6
CONTINUOUS
0
LAYER
2
OFF_LAYER
70
0
62
-7
6
CONTINUOUS
0
LAYER
2
FROZEN_LAYER
70
1
62
7
6
CONTINUOUS
0
ENDTAB
0
ENDSEC
0
SECTION
2
ENTITIES
0
LINE
8
VISIBLE
10
0.0
20
0.0
11
50.0
21
0.0
0
TEXT
8
VISIBLE
10
5.0
20
5.0
40
3.5
1
VISIBLE_DXF_NOTE
0
CIRCLE
8
OFF_LAYER
10
25.0
20
25.0
40
8.0
0
TEXT
8
OFF_LAYER
10
5.0
20
15.0
40
3.5
1
HIDDEN_OFF_NOTE
0
CIRCLE
8
FROZEN_LAYER
10
35.0
20
25.0
40
6.0
0
TEXT
8
FROZEN_LAYER
10
5.0
20
25.0
40
3.5
1
HIDDEN_FROZEN_NOTE
0
ENDSEC
0
EOF
";
    let svg_vis = r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="120mm" height="80mm" viewBox="0 0 120 80">
  <g data-layer="VIS" stroke="black">
    <line x1="10" y1="10" x2="100" y2="10" />
    <text x="10" y="25">VISIBLE_SVG_NOTE</text>
  </g>
  <g data-layer="HID" display="none">
    <circle cx="60" cy="40" r="15" />
    <text x="10" y="45">HIDDEN_SVG_NOTE</text>
  </g>
</svg>
"#;
    let dxf_in = tmp.path("layers.dxf");
    let svg_in = tmp.path("layers.svg");
    std::fs::write(&dxf_in, dxf_vis).unwrap();
    std::fs::write(&svg_in, svg_vis).unwrap();

    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    registry
        .call(
            "doc.import_drawing",
            json!({ "path": dxf_in.display().to_string(), "sheet_name": "dxf_layers" }),
            &mut session,
            &ui,
        )
        .expect("import layered DXF");
    registry
        .call(
            "doc.import_drawing",
            json!({ "path": svg_in.display().to_string(), "sheet_name": "svg_layers" }),
            &mut session,
            &ui,
        )
        .expect("import layered SVG");

    let dxf_svg_out = tmp.path("dxf_layers.svg");
    let dxf_dxf_out = tmp.path("dxf_layers.dxf");
    let svg_svg_out = tmp.path("svg_layers.svg");
    for (sheet, out) in [
        ("dxf_layers", &dxf_svg_out),
        ("dxf_layers", &dxf_dxf_out),
        ("svg_layers", &svg_svg_out),
    ] {
        registry
            .call(
                "doc.export_drawing_sheet",
                json!({ "sheet": sheet, "path": out.display().to_string() }),
                &mut session,
                &ui,
            )
            .expect("export layered imported sheet");
    }

    let dxf_as_svg = std::fs::read_to_string(&dxf_svg_out).unwrap();
    assert!(dxf_as_svg.contains("VISIBLE_DXF_NOTE"));
    assert!(
        !dxf_as_svg.contains("HIDDEN_OFF_NOTE") && !dxf_as_svg.contains("HIDDEN_FROZEN_NOTE"),
        "off/frozen DXF text notes must be excluded from exported SVG"
    );
    assert!(
        !dxf_as_svg.contains("<circle"),
        "off/frozen DXF circle entities must be excluded from exported SVG"
    );

    let dxf_as_dxf = std::fs::read_to_string(&dxf_dxf_out).unwrap();
    assert!(dxf_as_dxf.contains("VISIBLE_DXF_NOTE"));
    assert!(
        !dxf_as_dxf.contains("HIDDEN_OFF_NOTE")
            && !dxf_as_dxf.contains("HIDDEN_FROZEN_NOTE")
            && !dxf_as_dxf.contains("\nCIRCLE\n"),
        "off/frozen DXF layers must be excluded from exported DXF"
    );

    let svg_as_svg = std::fs::read_to_string(&svg_svg_out).unwrap();
    assert!(svg_as_svg.contains("VISIBLE_SVG_NOTE"));
    assert!(
        !svg_as_svg.contains("HIDDEN_SVG_NOTE") && !svg_as_svg.contains("<circle"),
        "display=none SVG layer entities and notes must be excluded from exported SVG"
    );
}

#[test]
fn svg_mixed_visible_and_hidden_groups_sharing_layer_honor_per_entity_visibility_in_both_orders() {
    let tmp = TempDirGuard::new("wave4c_svg_mixed_layer_visibility");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // Order A: visible anonymous <g> (layer "0") followed by hidden anonymous <g display="none">,
    // plus a visible named layer with a hidden child element.
    let svg_vis_then_hid = r#"<svg xmlns="http://www.w3.org/2000/svg" width="120mm" height="80mm" viewBox="0 0 120 80">
  <g stroke="black">
    <line x1="10" y1="10" x2="90" y2="10"/>
    <text x="15" y="20">ANON_VISIBLE_A</text>
    <circle cx="50" cy="40" r="9" display="none"/>
  </g>
  <g display="none">
    <circle cx="30" cy="30" r="8"/>
    <text x="15" y="45">ANON_HIDDEN_A</text>
  </g>
  <g data-layer="SHARED">
    <text x="15" y="60">SHARED_VISIBLE_A</text>
  </g>
  <g data-layer="SHARED" visibility="hidden">
    <text x="15" y="70">SHARED_HIDDEN_A</text>
  </g>
</svg>"#;

    // Order B: hidden anonymous <g display="none"> FIRST, followed by visible anonymous <g>,
    // plus hidden named layer FIRST followed by visible group on the same layer.
    let svg_hid_then_vis = r#"<svg xmlns="http://www.w3.org/2000/svg" width="120mm" height="80mm" viewBox="0 0 120 80">
  <g display="none">
    <circle cx="30" cy="30" r="8"/>
    <text x="15" y="45">ANON_HIDDEN_B</text>
  </g>
  <g stroke="black">
    <line x1="10" y1="10" x2="90" y2="10"/>
    <text x="15" y="20">ANON_VISIBLE_B</text>
  </g>
  <g data-layer="SHARED" display="none">
    <text x="15" y="70">SHARED_HIDDEN_B</text>
  </g>
  <g data-layer="SHARED">
    <text x="15" y="60">SHARED_VISIBLE_B</text>
  </g>
</svg>"#;

    let path_a = tmp.path("vis_then_hid.svg");
    let path_b = tmp.path("hid_then_vis.svg");
    std::fs::write(&path_a, svg_vis_then_hid).unwrap();
    std::fs::write(&path_b, svg_hid_then_vis).unwrap();

    for (sheet_name, path) in [("order_a", &path_a), ("order_b", &path_b)] {
        registry
            .call(
                "doc.import_drawing",
                json!({ "path": path.display().to_string(), "sheet_name": sheet_name }),
                &mut session,
                &ui,
            )
            .expect("import mixed visibility SVG");
    }

    let out_a = tmp.path("out_a.svg");
    let out_b = tmp.path("out_b.svg");
    for (sheet_name, out_path) in [("order_a", &out_a), ("order_b", &out_b)] {
        registry
            .call(
                "doc.export_drawing_sheet",
                json!({ "sheet": sheet_name, "path": out_path.display().to_string() }),
                &mut session,
                &ui,
            )
            .expect("export mixed visibility sheet");
    }

    let exported_a = std::fs::read_to_string(&out_a).unwrap();
    assert!(
        exported_a.contains("ANON_VISIBLE_A")
            && exported_a.contains("SHARED_VISIBLE_A")
            && exported_a.contains("<line"),
        "visible entities/notes must survive visible-then-hidden ordering: {exported_a}"
    );
    assert!(
        !exported_a.contains("ANON_HIDDEN_A")
            && !exported_a.contains("SHARED_HIDDEN_A")
            && !exported_a.contains("<circle"),
        "hidden groups/elements must be excluded in visible-then-hidden ordering: {exported_a}"
    );

    let exported_b = std::fs::read_to_string(&out_b).unwrap();
    assert!(
        exported_b.contains("ANON_VISIBLE_B")
            && exported_b.contains("SHARED_VISIBLE_B")
            && exported_b.contains("<line"),
        "visible entities/notes must survive hidden-then-visible ordering: {exported_b}"
    );
    assert!(
        !exported_b.contains("ANON_HIDDEN_B")
            && !exported_b.contains("SHARED_HIDDEN_B")
            && !exported_b.contains("<circle"),
        "hidden groups must be excluded in hidden-then-visible ordering: {exported_b}"
    );
}

#[test]
fn dxf_angular_dimensions_export_and_ordinate_dimensions_report_unmapped() {
    let tmp = TempDirGuard::new("dxf_ang_ord_export");
    let mut session = Session::new();
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();

    let dxf = "\
0
SECTION
2
HEADER
9
$ACADVER
1
AC1024
9
$INSUNITS
70
4
0
ENDSEC
0
SECTION
2
ENTITIES
0
LINE
8
OUTLINE
10
0.0
20
0.0
11
40.0
21
0.0
0
DIMENSION
8
DIMENSIONS
70
5
15
0.0
25
0.0
13
25.0
23
0.0
14
0.0
24
25.0
42
1.5707963267948966
1
90.0°
0
DIMENSION
8
DIMENSIONS
70
6
13
12.0
23
0.0
14
12.0
24
8.0
42
12.0
1
12.00_ORD
0
ENDSEC
0
EOF
";
    let dxf_path = tmp.path("ang_and_ord.dxf");
    std::fs::write(&dxf_path, dxf).unwrap();

    let import_out = registry
        .call(
            "doc.import_drawing",
            json!({ "path": dxf_path.display().to_string(), "sheet_name": "ang_sheet" }),
            &mut session,
            &ui,
        )
        .expect("import DXF with angular + ordinate dimensions");
    assert_eq!(
        import_out.result["report"]["preserved_counts"]["DIMENSION"],
        1
    );
    let unmapped = import_out.result["report"]["unmapped_entities"]
        .as_array()
        .expect("unmapped_entities array");
    assert_eq!(unmapped.len(), 1);
    assert_eq!(unmapped[0]["entity_type"], "DIMENSION");
    assert!(
        unmapped[0]["reason"]
            .as_str()
            .unwrap_or("")
            .contains("ordinate")
    );

    let svg_out_path = tmp.path("ang_sheet.svg");
    registry
        .call(
            "doc.export_drawing_sheet",
            json!({ "sheet": "ang_sheet", "path": svg_out_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("export angular sheet SVG");
    let svg = std::fs::read_to_string(&svg_out_path).unwrap();
    assert!(
        svg.contains("90.0°"),
        "preserved angular DIMENSION must render into exported SVG: {svg}"
    );
    assert!(
        !svg.contains("12.00_ORD"),
        "unmapped ordinate DIMENSION must not appear as ghost text in exported SVG: {svg}"
    );
}

#[test]
fn svg_nested_svg_reports_unmapped_without_corrupting_viewport_and_honors_inline_css_visibility() {
    let tmp = TempDirGuard::new("svg_nested_and_inline_css");
    let mut session = Session::new();
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();

    let svg_in = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="100mm" viewBox="0 0 200 100">
  <g data-layer="OUTLINE" stroke="black">
    <line x1="0" y1="20" x2="100" y2="20" />
    <svg x="10" y="10" width="20mm" height="10mm" viewBox="0 0 20 10">
      <rect x="0" y="0" width="20" height="10" />
    </svg>
    <line x1="10" y1="30" x2="190" y2="30" />
  </g>
  <g style="display: none !important; display: inline">
    <circle cx="40" cy="40" r="8" style="visibility: visible" />
    <text x="15" y="45">CSS_DISPLAY_NONE_HIDDEN</text>
  </g>
  <g visibility="visible" style="visibility: hidden !important; visibility: visible">
    <text x="15" y="60">CSS_VIS_HIDDEN_IMPORTANT</text>
  </g>
  <g style="visibility: hidden">
    <text x="15" y="75" style="visibility: visible">CSS_CHILD_OVERRIDE_VISIBLE</text>
  </g>
</svg>"#;
    let svg_path = tmp.path("nested_and_css.svg");
    std::fs::write(&svg_path, svg_in).unwrap();

    let import_out = registry
        .call(
            "doc.import_drawing",
            json!({ "path": svg_path.display().to_string(), "sheet_name": "nested_css" }),
            &mut session,
            &ui,
        )
        .expect("import SVG with nested <svg> and inline CSS visibility");
    let unmapped = import_out.result["report"]["unmapped_entities"]
        .as_array()
        .expect("unmapped_entities");
    assert_eq!(unmapped.len(), 1);
    assert_eq!(unmapped[0]["entity_type"], "<svg>");

    // Verify root sheet dimensions stayed 200x100 mm (not overwritten to 20x10 mm by nested <svg>)
    // and the second line after </svg> stayed at y = 100 - 30 = 70 mm, x = 10..190 mm.
    let sheet = session
        .drawing_sheet("nested_css")
        .expect("nested_css sheet");
    let dims = sheet.size.dimensions_mm();
    assert!(
        (dims[0] - 200.0).abs() < 1e-6 && (dims[1] - 100.0).abs() < 1e-6,
        "nested <svg> must not overwrite root viewport size: {:?}",
        sheet.size
    );
    let content = sheet.imported.as_ref().expect("imported content");
    let line_entities: Vec<_> = content
        .entities
        .iter()
        .filter(|e| e.layer == "OUTLINE")
        .collect();
    assert_eq!(
        line_entities.len(),
        2,
        "nested <svg> child <rect> must be skipped while both root <line>s stay intact"
    );
    match line_entities[1].curve {
        cadio_model::ImportedCurve2D::Line { start, end } => {
            assert!((start[0] - 10.0).abs() < 1e-6 && (start[1] - 70.0).abs() < 1e-6);
            assert!((end[0] - 190.0).abs() < 1e-6 && (end[1] - 70.0).abs() < 1e-6);
        }
        ref other => panic!("expected root <line>, got {other:?}"),
    }

    // Export SVG and verify inline CSS display:none and visibility:hidden !important exclude
    // hidden content while child style="visibility: visible" overrides parent visibility:hidden.
    let out_path = tmp.path("nested_css_out.svg");
    registry
        .call(
            "doc.export_drawing_sheet",
            json!({ "sheet": "nested_css", "path": out_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("export nested_css sheet");
    let exported = std::fs::read_to_string(&out_path).unwrap();
    assert!(
        exported.contains("CSS_CHILD_OVERRIDE_VISIBLE"),
        "child style=visibility:visible must render: {exported}"
    );
    assert!(
        !exported.contains("CSS_DISPLAY_NONE_HIDDEN")
            && !exported.contains("CSS_VIS_HIDDEN_IMPORTANT")
            && !exported.contains("<circle"),
        "inline CSS display:none and visibility:hidden !important must be excluded: {exported}"
    );
}

#[test]
fn dxf_diameter_uses_midpoint_center_and_exports_explicit_text_overrides() {
    let tmp = TempDirGuard::new("dxf_diam_and_override");
    let mut session = Session::new();
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();

    let dxf = concat!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
        "0\nSECTION\n2\nENTITIES\n",
        // Diameter (70=3): opposite endpoints (0,12) and (20,12) -> center (10,12), radius 10.
        "0\nDIMENSION\n8\nDIMENSIONS\n70\n3\n10\n0.0\n20\n12.0\n15\n20.0\n25\n12.0\n42\n20.0\n1\n4X %%c20 THRU\n",
        // Radius (70=4): center (40,10), rim (46,10) -> center (40,10), radius 6.
        "0\nDIMENSION\n8\nDIMENSIONS\n70\n4\n10\n40.0\n20\n10.0\n15\n46.0\n25\n10.0\n42\n6.0\n1\n2X R6 FILLET\n",
        // Linear (70=0) with `<>` substitution inside explicit override text.
        "0\nDIMENSION\n8\nDIMENSIONS\n70\n0\n13\n0.0\n23\n0.0\n14\n50.0\n24\n0.0\n10\n25.0\n20\n12.0\n42\n50.0\n1\nREF <> TYP\n",
        "0\nENDSEC\n0\nEOF\n",
    );
    let dxf_path = tmp.path("diam_override.dxf");
    std::fs::write(&dxf_path, dxf).unwrap();

    let import_out = registry
        .call(
            "doc.import_drawing",
            json!({ "path": dxf_path.display().to_string(), "sheet_name": "diam_sheet" }),
            &mut session,
            &ui,
        )
        .expect("import DXF diameter + overrides");
    assert_eq!(
        import_out.result["report"]["preserved_counts"]["DIMENSION"],
        3
    );

    let sheet = session
        .drawing_sheet("diam_sheet")
        .expect("diam_sheet present");
    let anns: Vec<_> = sheet.annotations.values().flatten().collect();
    assert_eq!(anns.len(), 3);
    match &anns[0].geometry {
        cadio_model::drawing::AnnotationGeometry::Diameter {
            center_mm,
            radius_mm,
            value_mm,
            ..
        } => {
            assert!(
                (center_mm[0] - 10.0).abs() < 1e-6 && (center_mm[1] - 12.0).abs() < 1e-6,
                "diameter center must be midpoint (10, 12) of (0,12)-(20,12), got {center_mm:?}"
            );
            assert!(
                (*radius_mm - 10.0).abs() < 1e-6,
                "diameter radius must be 10.0, got {radius_mm}"
            );
            assert!((*value_mm - 20.0).abs() < 1e-6);
        }
        other => panic!("expected Diameter annotation, got {other:?}"),
    }
    match &anns[1].geometry {
        cadio_model::drawing::AnnotationGeometry::Radius {
            center_mm,
            radius_mm,
            ..
        } => {
            assert!((center_mm[0] - 40.0).abs() < 1e-6 && (center_mm[1] - 10.0).abs() < 1e-6);
            assert!((*radius_mm - 6.0).abs() < 1e-6);
        }
        other => panic!("expected Radius annotation, got {other:?}"),
    }

    // Export BOTH SVG and DXF and verify explicit dimension text overrides survive end-to-end.
    let svg_out = tmp.path("diam_sheet.svg");
    let dxf_out = tmp.path("diam_sheet.dxf");
    for out_path in [&svg_out, &dxf_out] {
        registry
            .call(
                "doc.export_drawing_sheet",
                json!({ "sheet": "diam_sheet", "path": out_path.display().to_string() }),
                &mut session,
                &ui,
            )
            .expect("export diam_sheet");
    }
    let svg_text = std::fs::read_to_string(&svg_out).unwrap();
    assert!(
        svg_text.contains("4X Ø20 THRU")
            && svg_text.contains("2X R6 FILLET")
            && svg_text.contains("REF 50.00 TYP"),
        "exported SVG must carry all explicit DXF dimension text overrides: {svg_text}"
    );
    let dxf_text = std::fs::read_to_string(&dxf_out).unwrap();
    assert!(
        dxf_text.contains("4X %%c20 THRU")
            && dxf_text.contains("2X R6 FILLET")
            && dxf_text.contains("REF 50.00 TYP"),
        "exported DXF must carry all explicit DXF dimension text overrides in ASCII DXF syntax: {dxf_text}"
    );
}

#[test]
fn dxf_leader_renders_single_callout_without_duplicate_lines_or_fabricated_label() {
    let tmp = TempDirGuard::new("dxf_leader_single");
    let mut session = Session::new();
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();

    let dxf = concat!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
        "0\nSECTION\n2\nENTITIES\n",
        // 1. Untexted 2-vertex LEADER: (10,10) -> (30,25) => exactly 1 line, zero text.
        "0\nLEADER\n8\nCALLOUTS\n10\n10.0\n20\n10.0\n10\n30.0\n20\n25.0\n",
        // 2. Texted 3-vertex MLEADER: (40,10) -> (50,20) -> (65,20) => exactly 2 lines, 1 label.
        "0\nMLEADER\n8\nCALLOUTS\n10\n40.0\n20\n10.0\n10\n50.0\n20\n20.0\n10\n65.0\n20\n20.0\n304\nBREAK EDGE\n",
        // 3. Degenerate 1-vertex LEADER => reported unmapped, not preserved.
        "0\nLEADER\n8\nCALLOUTS\n10\n5.0\n20\n5.0\n",
        "0\nENDSEC\n0\nEOF\n",
    );
    let dxf_path = tmp.path("leaders.dxf");
    std::fs::write(&dxf_path, dxf).unwrap();

    let import_out = registry
        .call(
            "doc.import_drawing",
            json!({ "path": dxf_path.display().to_string(), "sheet_name": "leader_sheet" }),
            &mut session,
            &ui,
        )
        .expect("import DXF leaders");
    assert_eq!(import_out.result["report"]["preserved_counts"]["LEADER"], 1);
    assert_eq!(
        import_out.result["report"]["preserved_counts"]["MLEADER"],
        1
    );
    let unmapped = import_out.result["report"]["unmapped_entities"]
        .as_array()
        .expect("unmapped_entities");
    assert_eq!(unmapped.len(), 1);
    assert_eq!(unmapped[0]["entity_type"], "LEADER");

    let svg_out = tmp.path("leader_sheet.svg");
    let dxf_out = tmp.path("leader_sheet.dxf");
    for out_path in [&svg_out, &dxf_out] {
        registry
            .call(
                "doc.export_drawing_sheet",
                json!({ "sheet": "leader_sheet", "path": out_path.display().to_string() }),
                &mut session,
                &ui,
            )
            .expect("export leader_sheet");
    }

    let svg_text = std::fs::read_to_string(&svg_out).unwrap();
    assert!(
        !svg_text.contains(">LEADER<"),
        "untexted DXF LEADER must not emit fabricated 'LEADER' text in SVG: {svg_text}"
    );
    assert_eq!(
        svg_text.matches("BREAK EDGE").count(),
        1,
        "texted MLEADER must render its label exactly once in SVG: {svg_text}"
    );
    // Count <line> inside the callout group: 1 segment (2-vertex) + 2 segments (3-vertex) = 3 lines.
    let callout_group = svg_text
        .split("<g id=\"callout\"")
        .nth(1)
        .and_then(|rest| rest.split("</g>").next())
        .expect("callout group in SVG");
    assert_eq!(
        callout_group.matches("<line ").count(),
        3,
        "expected exactly 3 leader line segments (1 + 2), got: {callout_group}"
    );

    let dxf_text = std::fs::read_to_string(&dxf_out).unwrap();
    assert!(
        !dxf_text.contains("\nLEADER\n"),
        "untexted DXF LEADER must not emit fabricated 'LEADER' text in DXF: {dxf_text}"
    );
    assert_eq!(
        dxf_text.matches("BREAK EDGE").count(),
        1,
        "texted MLEADER must emit its text once in DXF: {dxf_text}"
    );
    let parsed_dxf = cadio_exchange::read_dxf_str(&dxf_text).expect("parse exported leader DXF");
    let callout_lines = parsed_dxf
        .entities
        .iter()
        .filter(|e| {
            matches!(
                e,
                cadio_exchange::DxfEntity::Line { layer, .. }
                    if layer == cadio_exchange::LAYER_CALLOUT
            )
        })
        .count();
    assert_eq!(
        callout_lines, 3,
        "expected exactly 3 CALLOUT LINE entities in exported DXF, got {callout_lines}"
    );
}

#[test]
fn svg_css_px_coordinates_respect_scaled_viewbox_and_dxf_text_preserves_height_and_rotation() {
    let tmp = TempDirGuard::new("svg_px_and_dxf_text_fmt");
    let mut session = Session::new();
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();

    // 1. SVG with 2x scaled viewBox (200x100 mm over viewBox 0 0 100 50):
    //    `10px` MUST equal `10` user units -> scaled by 2.0 to 20.0 mm (NOT 2.646 mm).
    let svg_in = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="100mm" viewBox="0 0 100 50">
  <g data-layer="PX_TEST" stroke="black">
    <line x1="0" y1="10" x2="10px" y2="10" />
    <line x1="0" y1="20" x2="10" y2="20" />
  </g>
</svg>"#;
    let svg_path = tmp.path("px_viewbox.svg");
    std::fs::write(&svg_path, svg_in).unwrap();
    registry
        .call(
            "doc.import_drawing",
            json!({ "path": svg_path.display().to_string(), "sheet_name": "px_sheet" }),
            &mut session,
            &ui,
        )
        .expect("import SVG px viewBox");
    let px_sheet = session.drawing_sheet("px_sheet").expect("px_sheet");
    let px_ents = &px_sheet.imported.as_ref().expect("imported").entities;
    assert_eq!(px_ents.len(), 2);
    let (end_px, end_bare) = match (&px_ents[0].curve, &px_ents[1].curve) {
        (
            cadio_model::ImportedCurve2D::Line { end: a, .. },
            cadio_model::ImportedCurve2D::Line { end: b, .. },
        ) => (*a, *b),
        other => panic!("expected two lines, got {other:?}"),
    };
    assert!(
        (end_px[0] - 20.0).abs() < 1e-6 && (end_bare[0] - 20.0).abs() < 1e-6,
        "10px must match bare 10 user units under 2x viewBox (20 mm), got px={end_px:?} bare={end_bare:?}"
    );

    // 2. Tall rotated DXF TEXT (height=12.0 mm, rotation=45.0 deg) preserves height & rotation
    //    across SVG, PDF, and DXF export.
    let dxf_in = concat!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
        "0\nSECTION\n2\nENTITIES\n",
        "0\nLINE\n8\nOUTLINE\n10\n0.0\n20\n0.0\n11\n80.0\n21\n0.0\n",
        "0\nTEXT\n8\nNOTES\n10\n20.0\n20\n30.0\n40\n12.0\n50\n45.0\n1\nROTATED NOTE\n",
        "0\nENDSEC\n0\nEOF\n",
    );
    let dxf_path = tmp.path("tall_rot_text.dxf");
    std::fs::write(&dxf_path, dxf_in).unwrap();
    registry
        .call(
            "doc.import_drawing",
            json!({ "path": dxf_path.display().to_string(), "sheet_name": "rot_sheet" }),
            &mut session,
            &ui,
        )
        .expect("import tall rotated DXF text");

    let svg_out = tmp.path("rot_sheet.svg");
    let pdf_out = tmp.path("rot_sheet.pdf");
    let dxf_out = tmp.path("rot_sheet.dxf");
    for out_path in [&svg_out, &pdf_out, &dxf_out] {
        registry
            .call(
                "doc.export_drawing_sheet",
                json!({ "sheet": "rot_sheet", "path": out_path.display().to_string() }),
                &mut session,
                &ui,
            )
            .expect("export rot_sheet");
    }

    let svg_text = std::fs::read_to_string(&svg_out).unwrap();
    assert!(
        svg_text.contains("ROTATED NOTE")
            && svg_text.contains("font-size=\"12\"")
            && svg_text.contains("rotate(-45 "),
        "exported SVG must preserve tall font-size=12 and rotate(-45): {svg_text}"
    );

    let pdf_bytes = std::fs::read(&pdf_out).unwrap();
    let pdf_str = String::from_utf8_lossy(&pdf_bytes);
    assert!(
        pdf_str.contains("(ROTATED NOTE)") && pdf_str.contains(" Tm (ROTATED NOTE)"),
        "exported PDF must emit rotated Tm text matrix for ROTATED NOTE"
    );

    let dxf_text = std::fs::read_to_string(&dxf_out).unwrap();
    let parsed = cadio_exchange::read_dxf_str(&dxf_text).expect("re-parse exported DXF");
    let text_ent = parsed
        .entities
        .iter()
        .find_map(|e| match e {
            cadio_exchange::DxfEntity::Text {
                height,
                rotation_deg,
                text,
                ..
            } if text == "ROTATED NOTE" => Some((*height, *rotation_deg)),
            _ => None,
        })
        .expect("ROTATED NOTE TEXT entity in exported DXF");
    assert!(
        (text_ent.0 - 12.0).abs() < 1e-4 && (text_ent.1 - 45.0).abs() < 1e-4,
        "exported DXF TEXT must preserve height=12.0 and rotation=45.0, got {text_ent:?}"
    );
}

#[test]
fn dxf_type0_rotated_linear_dim_projects_along_axis_and_svg_font_size_uses_viewbox_scale() {
    let tmp = TempDirGuard::new("dxf_rot_lin_and_svg_font");
    let mut session = Session::new();
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();

    // 1. DXF type-0 rotated linear dimensions: aligned witness origins (50=0 on (0,0)-(10,0) and
    //    50=90 on (0,0)-(0,10)) preserve cleanly with exact 10.0 mm span and origins, while
    //    staggered off-axis origins ((0,0)-(10,10) with 50=0 / 50=90) report unmapped without
    //    relocating the second witness origin.
    let dxf_in = concat!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
        "0\nSECTION\n2\nENTITIES\n",
        "0\nDIMENSION\n8\nDIMENSIONS\n70\n0\n13\n0.0\n23\n0.0\n14\n10.0\n24\n0.0\n10\n10.0\n20\n15.0\n50\n0.0\n",
        "0\nDIMENSION\n8\nDIMENSIONS\n70\n0\n13\n0.0\n23\n0.0\n14\n0.0\n24\n10.0\n10\n15.0\n20\n10.0\n50\n90.0\n",
        "0\nDIMENSION\n8\nDIMENSIONS\n70\n0\n13\n0.0\n23\n0.0\n14\n10.0\n24\n10.0\n10\n10.0\n20\n15.0\n50\n0.0\n",
        "0\nDIMENSION\n8\nDIMENSIONS\n70\n0\n13\n0.0\n23\n0.0\n14\n10.0\n24\n10.0\n10\n15.0\n20\n10.0\n50\n90.0\n",
        "0\nENDSEC\n0\nEOF\n",
    );
    let dxf_path = tmp.path("rot_lin.dxf");
    std::fs::write(&dxf_path, dxf_in).unwrap();
    let dxf_out = registry
        .call(
            "doc.import_drawing",
            json!({ "path": dxf_path.display().to_string(), "sheet_name": "rot_lin" }),
            &mut session,
            &ui,
        )
        .expect("import rotated linear DXF dims");
    let unmapped = dxf_out.result["report"]["unmapped_entities"]
        .as_array()
        .unwrap();
    assert_eq!(
        unmapped.len(),
        2,
        "staggered off-axis type-0 dims must report unmapped"
    );
    assert!(
        unmapped
            .iter()
            .all(|u| u["reason"].as_str().unwrap().contains("witness origins"))
    );
    let sheet = session.drawing_sheet("rot_lin").expect("rot_lin");
    let anns: Vec<_> = sheet.annotations.values().flatten().collect();
    assert_eq!(anns.len(), 2);
    match &anns[0].geometry {
        cadio_model::drawing::AnnotationGeometry::Linear {
            start_mm,
            end_mm,
            value_mm,
            ..
        } => {
            assert!((start_mm[1] - end_mm[1]).abs() < 1e-6 && (*value_mm - 10.0).abs() < 1e-6);
        }
        other => panic!("expected Linear annotation, got {other:?}"),
    }
    match &anns[1].geometry {
        cadio_model::drawing::AnnotationGeometry::Linear {
            start_mm,
            end_mm,
            value_mm,
            ..
        } => {
            assert!((start_mm[0] - end_mm[0]).abs() < 1e-6 && (*value_mm - 10.0).abs() < 1e-6);
        }
        other => panic!("expected Linear annotation, got {other:?}"),
    }

    // 2. SVG <text font-size="5"> under width="100mm" viewBox="0 0 100 100" scales to 5.0 mm
    //    (not 1.323 mm) and rotated <text transform="rotate(-30 20 20)"> preserves 30 deg rotation.
    let svg_in = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <g data-layer="NOTES">
    <text x="10" y="20" font-size="5">SCALED FIVE MM</text>
    <text x="20" y="40" font-size="6" transform="rotate(-30 20 40)">ROTATED SVG</text>
  </g>
</svg>"#;
    let svg_path = tmp.path("svg_font.svg");
    std::fs::write(&svg_path, svg_in).unwrap();
    registry
        .call(
            "doc.import_drawing",
            json!({ "path": svg_path.display().to_string(), "sheet_name": "svg_font" }),
            &mut session,
            &ui,
        )
        .expect("import SVG font-size");
    let svg_sheet = session.drawing_sheet("svg_font").expect("svg_font");
    let texts = &svg_sheet.imported.as_ref().expect("imported").texts;
    assert_eq!(texts.len(), 2);
    assert!(
        (texts[0].height_mm - 5.0).abs() < 1e-6,
        "font-size=5 under 100mm/100 viewBox must be 5.0 mm, got {}",
        texts[0].height_mm
    );
    assert!(
        (texts[1].height_mm - 6.0).abs() < 1e-6 && (texts[1].rotation_deg - 30.0).abs() < 1e-4,
        "rotated SVG text must preserve height=6.0 and rotation=30.0, got {:?}",
        texts[1]
    );
}

#[test]
fn svg_root_display_none_and_visibility_hidden_propagate_to_children() {
    let tmp = TempDirGuard::new("svg_root_vis");
    let mut session = Session::new();
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();

    // 1. Root `<svg display="none">` hides all descendants, even with child `visibility="visible"`.
    let svg_none = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="80mm" viewBox="0 0 100 80" display="none" stroke="black">
  <line x1="10" y1="10" x2="80" y2="10" />
  <text x="10" y="30" visibility="visible">ROOT_DISPLAY_NONE_BLOCKED</text>
</svg>"#;
    // 2. Root `<svg visibility="hidden">` hides children unless overridden by `visibility="visible"`.
    let svg_hidden = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="80mm" viewBox="0 0 100 80" visibility="hidden">
  <circle cx="50" cy="40" r="10" />
  <text x="10" y="25">ROOT_HIDDEN_TEXT</text>
  <text x="10" y="50" visibility="visible">ROOT_HIDDEN_CHILD_SHOWN</text>
</svg>"#;
    let p_none = tmp.path("root_none.svg");
    let p_hid = tmp.path("root_hid.svg");
    std::fs::write(&p_none, svg_none).unwrap();
    std::fs::write(&p_hid, svg_hidden).unwrap();

    for (name, path) in [("root_none", &p_none), ("root_hid", &p_hid)] {
        registry
            .call(
                "doc.import_drawing",
                json!({ "path": path.display().to_string(), "sheet_name": name }),
                &mut session,
                &ui,
            )
            .expect("import root visibility SVG");
    }
    let out_none = tmp.path("out_none.svg");
    let out_hid = tmp.path("out_hid.svg");
    for (name, out) in [("root_none", &out_none), ("root_hid", &out_hid)] {
        registry
            .call(
                "doc.export_drawing_sheet",
                json!({ "sheet": name, "path": out.display().to_string() }),
                &mut session,
                &ui,
            )
            .expect("export root visibility SVG");
    }

    let exported_none = std::fs::read_to_string(&out_none).unwrap();
    assert!(
        !exported_none.contains("ROOT_DISPLAY_NONE_BLOCKED")
            && !exported_none.contains("<line x1=\"10\""),
        "root display=none must hide all descendants: {exported_none}"
    );

    let exported_hid = std::fs::read_to_string(&out_hid).unwrap();
    assert!(
        exported_hid.contains("ROOT_HIDDEN_CHILD_SHOWN"),
        "child visibility=visible under root visibility=hidden must render: {exported_hid}"
    );
    assert!(
        !exported_hid.contains("ROOT_HIDDEN_TEXT") && !exported_hid.contains("<circle"),
        "unoverridden children under root visibility=hidden must stay hidden: {exported_hid}"
    );
}
