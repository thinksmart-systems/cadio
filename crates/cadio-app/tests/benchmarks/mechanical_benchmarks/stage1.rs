use std::path::Path;

use cadio_app::session::{Registry, Session};
use serde_json::json;

use super::{
    TempDir, assert_closed_solid, call_strict, feature_body, parse_stdout_json, run_cadio_cli,
    save_session_via_doc_save, strict_registry, verify_step_and_stl_exports,
};

#[test]
fn stage1_step_interop_bracket_benchmark() {
    let dir = TempDir::new("stage1-step");
    let registry = strict_registry();
    let mut session = Session::new();
    session.set_name("Stage 1 STEP Interop Bracket".to_owned());

    let plate = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 40.0, "height": 24.0, "below": 5.0, "above": 5.0, "name": "Bracket Plate" }),
    )["id"]
        .as_str()
        .expect("plate id")
        .to_owned();
    call_strict(
        &registry,
        &mut session,
        "doc.cut_hole",
        json!({ "id": plate, "radius": 4.0 }),
    );

    let body = assert_closed_solid(&session, &plate, "stage1-step");
    let faces = body.face_count();
    let shells = body.shells.len();
    let volume = cadio_kernel::mass::volume(&body);
    assert!(
        faces > 6,
        "a bored plate has more faces than a box: {faces}"
    );
    assert_eq!(shells, 1, "a bored plate is one solid shell");

    let step_path = dir.path().join("bracket.step");
    let exported = call_strict(
        &registry,
        &mut session,
        "doc.export_step",
        json!({ "id": plate, "path": step_path.to_string_lossy() }),
    );
    assert_eq!(exported["faces"], json!(faces));
    let step_text = std::fs::read_to_string(&step_path).expect("read exported STEP");
    assert!(step_text.starts_with("ISO-10303-21;"), "STEP header");
    assert!(
        step_text.contains("FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));"),
        "the writer states the AP214 schema it writes"
    );
    assert!(step_text.contains("MANIFOLD_SOLID_BREP"));

    // Read the file back: the same topology and the same conserved volume.
    let (roundtrip, unit) = cadio_exchange::read_step(&step_path).expect("STEP round-trip");
    assert_eq!(unit, cadio_model::Unit::Millimetre);
    cadio_kernel::validate::validate(&roundtrip).expect("round-trip body validates");
    assert_eq!(roundtrip.face_count(), faces, "face topology round-trips");
    assert_eq!(roundtrip.shells.len(), shells, "shell topology round-trips");
    let roundtrip_volume = cadio_kernel::mass::volume(&roundtrip);
    assert!(
        (roundtrip_volume - volume).abs() < 1e-2,
        "conserved volume {volume} vs {roundtrip_volume}"
    );

    // Import the same file into another document through the command layer.
    let mut imported = Session::new();
    let read = call_strict(
        &registry,
        &mut imported,
        "doc.import_step",
        json!({ "path": step_path.to_string_lossy() }),
    );
    let imported_id = read["id"].as_str().expect("imported id").to_owned();
    let imported_body = assert_closed_solid(&imported, &imported_id, "stage1-step import");
    assert_eq!(imported_body.face_count(), faces);
    assert!(
        (cadio_kernel::mass::volume(&imported_body) - volume).abs() < 1e-2,
        "the imported body is the exported one"
    );

    println!(
        "BENCHMARK stage1_step_interop_bracket: faces={faces}, shells={shells}, volume={volume:.4}, roundtrip_volume={roundtrip_volume:.4}, step_bytes={}",
        step_text.len()
    );
}

/// Stage 1 kernel closure: a multi-body boolean cut and join, a tangent-chain edge fillet, and a
/// curved shell, each landing as a valid closed manifold with positive volume.
#[test]
fn stage1_unified_boolean_tangent_fillet_shell_benchmark() {
    let registry = strict_registry();
    let mut session = Session::new();
    session.set_name("Stage 1 Kernel Closure Bracket".to_owned());

    // A plate with a bore cut through it, the bore placed as the tool body.
    let plate = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 40.0, "height": 40.0, "below": 5.0, "above": 5.0, "name": "Plate" }),
    )["id"]
        .as_str()
        .expect("plate id")
        .to_owned();
    let bore = call_strict(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({ "radius": 5.0, "height": 30.0, "name": "Bore Tool" }),
    )["id"]
        .as_str()
        .expect("bore id")
        .to_owned();
    call_strict(
        &registry,
        &mut session,
        "doc.place",
        json!({ "id": bore, "x": 0.0, "y": 0.0, "z": 0.0 }),
    );
    let cut = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::BOOLEAN,
        json!({ "a": plate, "b": bore, "operation": "difference" }),
    )["id"]
        .as_str()
        .expect("cut id")
        .to_owned();
    let cut_body = assert_closed_solid(&session, &cut, "stage1-boolean");
    let plate_volume = 40.0 * 40.0 * 10.0;
    let bore_volume = std::f64::consts::PI * 5.0 * 5.0 * 10.0;
    let cut_volume = cadio_kernel::mass::volume(&cut_body);
    assert!(
        (cut_volume - (plate_volume - bore_volume)).abs() < 1.0,
        "the cut keeps the plate less the bore: {cut_volume} vs {}",
        plate_volume - bore_volume
    );

    // A boss joins the cut plate as a second body through the multi-body boolean. It sits clear
    // of the bore and well inside the plate's footprint, so the union meets no tangent face.
    let boss = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 10.0, "height": 10.0, "below": 10.0, "above": 3.0, "name": "Boss" }),
    )["id"]
        .as_str()
        .expect("boss id")
        .to_owned();
    call_strict(
        &registry,
        &mut session,
        "doc.place",
        json!({ "id": boss, "x": 12.0, "y": 0.0, "z": 0.0 }),
    );
    let joined = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::BOOLEAN,
        json!({ "a": cut, "b": boss, "operation": "union", "fuzzy_tolerance": 0.001 }),
    )["id"]
        .as_str()
        .expect("joined id")
        .to_owned();
    let joined_body = assert_closed_solid(&session, &joined, "stage1-boolean join");
    let joined_volume = cadio_kernel::mass::volume(&joined_body);
    assert!(
        joined_volume > cut_volume,
        "the boss stands on the plate: {joined_volume} vs {cut_volume}"
    );

    // A tangent-chain edge fillet rounds a box without tearing its topology.
    let boxed = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 24.0, "height": 18.0, "below": 4.0, "above": 4.0, "name": "Filleted Block" }),
    )["id"]
        .as_str()
        .expect("box id")
        .to_owned();
    let box_volume = 24.0 * 18.0 * 8.0;
    call_strict(
        &registry,
        &mut session,
        cadio_model::commands::FILLET,
        json!({ "id": boxed, "seed_edge": 0, "tangent_chain": true, "radius": 1.2 }),
    );
    let filleted_body = assert_closed_solid(&session, &boxed, "stage1-fillet");
    assert!(
        filleted_body.face_count() > 6,
        "the fillet adds faces: {}",
        filleted_body.face_count()
    );
    assert!(
        cadio_kernel::mass::volume(&filleted_body) < box_volume,
        "a fillet removes the corner material"
    );

    // A curved shell keeps a positive wall thickness and stays a closed solid.
    let collar = call_strict(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({ "radius": 12.0, "height": 20.0, "name": "Curved Collar" }),
    )["id"]
        .as_str()
        .expect("collar id")
        .to_owned();
    let collar_volume = cadio_kernel::mass::volume(&feature_body(&session, &collar));
    let shelled = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::SHELL,
        json!({ "id": collar, "wall": 2.0, "open": "top" }),
    )["id"]
        .as_str()
        .expect("shelled id")
        .to_owned();
    let shell_body = assert_closed_solid(&session, &shelled, "stage1-shell");
    let shell_volume = cadio_kernel::mass::volume(&shell_body);
    assert!(
        shell_volume > 0.0 && shell_volume < collar_volume,
        "the 2.0 mm wall leaves a hollow of {shell_volume} inside {collar_volume}"
    );

    println!(
        "BENCHMARK stage1_unified_boolean_tangent_fillet_shell: cut={cut_volume:.4}, joined={joined_volume:.4}, filleted={:.4}, shell={shell_volume:.4}",
        cadio_kernel::mass::volume(&filleted_body)
    );
}

/// Stage 1 cross-file closure: a linked external sub-assembly, its BOM row, its mass properties,
/// and a reload after the leaf file changes on disk.
#[test]
fn stage1_external_subassembly_bom_benchmark() {
    let dir = TempDir::new("stage1-links");
    let registry = strict_registry();

    let leaf_path = dir.path().join("bracket.cadio");
    write_part_file(&registry, &leaf_path, 16.0);
    let root_path = dir.path().join("root.cadio");

    let mut session = Session::new();
    session.set_name("Stage 1 External Sub-Assembly".to_owned());
    call_strict(
        &registry,
        &mut session,
        "doc.save",
        json!({ "path": root_path.to_string_lossy() }),
    );
    session.set_link_root(root_path.parent().map(Path::to_path_buf));
    call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 30.0, "height": 20.0, "below": 1.0, "above": 1.0, "name": "Base" }),
    );
    let linked = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::LINK_COMPONENT,
        json!({ "path": "bracket.cadio", "definition": "bracket", "place": true, "quantity": 2 }),
    );
    assert_eq!(linked["definition"], json!("bracket"));
    assert_eq!(linked["parts"], json!(1), "the leaf file states one part");
    let definition = linked["definitions"][0]
        .as_str()
        .expect("a linked definition")
        .to_owned();
    assert_eq!(
        linked["occurrences"].as_array().map(Vec::len),
        Some(1),
        "the link placed one occurrence"
    );
    call_strict(
        &registry,
        &mut session,
        "doc.save",
        json!({ "path": root_path.to_string_lossy() }),
    );

    let text = std::fs::read_to_string(&root_path).expect("read the root document");
    assert!(
        text.contains("! link bracket "),
        "the link is stated: {text}"
    );
    assert!(!text.contains(&dir.path().to_string_lossy().to_string()));

    let bom = call_strict(&registry, &mut session, "observe.bom", json!({}));
    let rows = bom.as_array().expect("bom rows");
    let bracket = rows
        .iter()
        .find(|row| row["definition"] == json!(definition))
        .expect("the linked part is on the bill");
    assert_eq!(
        bracket["quantity"],
        json!(2),
        "the placement quantity multiplies the part"
    );
    assert_eq!(bracket["source_path"], json!("bracket.cadio"));
    assert_eq!(bracket["unit"], json!("mm"));
    let before_volume = bracket["volume"].as_f64().expect("a measured volume");
    assert!(before_volume > 0.0, "the linked part is measured");
    let before_area = bracket["area"].as_f64().expect("a measured area");
    assert!(before_area > 0.0, "the linked part is measured in area");

    // The leaf changes on disk; the link notices and reloads the definition in one step.
    write_part_file(&registry, &leaf_path, 24.0);
    let reloaded = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::RELOAD_LINKS,
        json!({}),
    );
    assert_eq!(
        reloaded["reloaded"].as_array().map(Vec::len),
        Some(1),
        "the edited leaf is reloaded: {reloaded}"
    );
    assert!(reloaded["failures"].as_array().is_some_and(Vec::is_empty));
    let after_bom = call_strict(&registry, &mut session, "observe.bom", json!({}));
    let after = after_bom
        .as_array()
        .expect("bom rows")
        .iter()
        .find(|row| row["definition"] == json!(definition))
        .expect("the reloaded link is still on the bill");
    let after_volume = after["volume"].as_f64().expect("a measured volume");
    assert!(
        after_volume > before_volume,
        "the wider leaf measures more: {before_volume} -> {after_volume}"
    );

    // The reloaded definition is a real, closed solid.
    assert_closed_solid(&session, &definition, "stage1-links");
    println!(
        "BENCHMARK stage1_external_subassembly_bom: definition={definition}, quantity=2, volume={before_volume:.4} -> {after_volume:.4}, area={before_area:.4}"
    );
}

/// Write one box part as a `.cadio` document, so a link reads a real file.
fn write_part_file(registry: &Registry, path: &Path, width: f64) {
    let mut part = Session::new();
    call_strict(
        registry,
        &mut part,
        cadio_model::commands::CREATE_BODY,
        json!({ "name": "bracket_plate", "width": width, "height": 12.0, "below": 2.0, "above": 2.0 }),
    );
    let text = program::save(&part).to_text();
    std::fs::write(path, text).expect("write the part file");
}

/// Stage 1 drafting closure: a sheet with orthographic, section, detail and auxiliary views, a
/// toleranced datum dimension, and the resolved sheet written out as DXF, SVG and vector PDF.
#[test]
fn stage1_production_drawing_sheet_benchmark() {
    let dir = TempDir::new("stage1-sheet");
    let registry = strict_registry();
    let mut session = Session::new();

    let plate = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 40.0, "height": 24.0, "below": 5.0, "above": 5.0, "name": "Flange Plate" }),
    )["id"]
        .as_str()
        .expect("plate id")
        .to_owned();
    call_strict(
        &registry,
        &mut session,
        "doc.cut_hole",
        json!({ "id": plate, "radius": 4.0 }),
    );
    let rim = session
        .features()
        .iter()
        .find(|feature| feature.id == plate)
        .and_then(|feature| feature.body.as_ref())
        .and_then(|body| {
            body.edges.iter().find(|edge| {
                matches!(
                    body.curve(edge.curve),
                    Some(cadio_model::CurveDef::Circle { .. })
                )
            })
        })
        .map(|edge| edge.id.value())
        .expect("the bore states a circular rim");

    let sheet = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_DRAWING_SHEET,
        json!({ "name": "flange_sheet", "size": "a3", "scale": 1.0 }),
    );
    assert_eq!(sheet["size_mm"], json!([420.0, 297.0]));
    call_strict(
        &registry,
        &mut session,
        cadio_model::commands::ADD_DRAWING_VIEW,
        json!({
            "sheet": "flange_sheet",
            "view": "front",
            "kind": "orthographic",
            "direction": "front",
            "origin_mm": [20.0, 40.0]
        }),
    );
    call_strict(
        &registry,
        &mut session,
        cadio_model::commands::ADD_DRAWING_VIEW,
        json!({
            "sheet": "flange_sheet",
            "view": "section",
            "kind": "section",
            "plane_origin_mm": [0.0, 0.0, 0.0],
            "plane_normal_mm": [0.0, 1.0, 0.0],
            "view_direction_mm": [0.0, -1.0, 0.0],
            "up_mm": [0.0, 0.0, 1.0],
            "origin_mm": [20.0, 160.0],
            "label": "SECTION A-A"
        }),
    );
    call_strict(
        &registry,
        &mut session,
        cadio_model::commands::ADD_DRAWING_VIEW,
        json!({
            "sheet": "flange_sheet",
            "view": "detail",
            "kind": "detail",
            "parent": "front",
            "crop_center_mm": [0.0, 0.0],
            "crop_radius_mm": 8.0,
            "origin_mm": [200.0, 40.0],
            "scale": 2.0,
            "label": "DETAIL A"
        }),
    );
    let sheet = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::ADD_DRAWING_VIEW,
        json!({
            "sheet": "flange_sheet",
            "view": "aux",
            "kind": "auxiliary",
            "view_direction_mm": [-1.0, -1.0, 0.0],
            "up_mm": [0.0, 0.0, 1.0],
            "origin_mm": [300.0, 40.0]
        }),
    );
    let names: Vec<&str> = sheet["views"]
        .as_array()
        .expect("views")
        .iter()
        .map(|view| view["name"].as_str().expect("a view name"))
        .collect();
    assert_eq!(names, vec!["aux", "detail", "front", "section"]);

    let annotation = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::ADD_DRAWING_ANNOTATION,
        json!({
            "sheet": "flange_sheet",
            "view": "front",
            "kind": "diameter",
            "body": plate,
            "entity_id": rim,
            "tolerance": "limits",
            "upper": 8.05,
            "lower": 7.95,
            "datums": ["A"]
        }),
    );
    let measured = annotation["value_mm"]
        .as_f64()
        .expect("a measured diameter");
    assert!(
        (measured - 8.0).abs() < 1e-6,
        "the bore's rim measures Ø8, and it measured {measured}"
    );
    assert_eq!(annotation["datums"], json!(["A"]));

    let dxf_path = dir.path().join("sheet.dxf");
    let dxf = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::EXPORT_DRAWING_SHEET,
        json!({ "sheet": "flange_sheet", "path": dxf_path.to_string_lossy() }),
    );
    assert_eq!(dxf["format"], json!("dxf"));
    assert_eq!(
        dxf["views"],
        json!(["aux", "detail", "front", "section"]),
        "every view is written: {dxf}"
    );
    assert_eq!(dxf["size_mm"], json!([420.0, 297.0]));
    assert!(dxf["annotations"].as_u64().unwrap_or_default() >= 1);
    let dxf_text = std::fs::read_to_string(&dxf_path).expect("read the DXF");
    assert!(
        dxf_text.contains("SECTION") && dxf_text.contains("ENTITIES"),
        "a DXF states its SECTION and its ENTITIES"
    );
    assert!(dxf_text.contains("CALLOUT") && dxf_text.contains("SHEET"));
    assert_eq!(
        std::fs::read(&dxf_path).expect("dxf bytes").len(),
        dxf["bytes"].as_u64().expect("bytes") as usize
    );

    let svg_path = dir.path().join("sheet.svg");
    let svg = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::EXPORT_DRAWING_SHEET,
        json!({ "sheet": "flange_sheet", "path": svg_path.to_string_lossy() }),
    );
    assert_eq!(svg["format"], json!("svg"));
    let svg_text = std::fs::read_to_string(&svg_path).expect("read the SVG");
    assert!(svg_text.contains("<svg"), "an SVG states its root element");
    assert!(svg_text.contains("420mm") && svg_text.contains("297mm"));
    assert!(
        svg_text.contains("<g"),
        "the geometry is grouped by semantic"
    );
    assert!(svg["curves"].as_u64().unwrap_or_default() > 0);

    let pdf_path = dir.path().join("sheet.pdf");
    let pdf = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::EXPORT_DRAWING_SHEET,
        json!({ "sheet": "flange_sheet", "path": pdf_path.to_string_lossy() }),
    );
    assert_eq!(pdf["format"], json!("pdf"));
    let pdf_bytes = std::fs::read(&pdf_path).expect("read the PDF");
    assert!(pdf_bytes.starts_with(b"%PDF-1.4"), "a PDF 1.4 header");
    assert!(
        String::from_utf8_lossy(&pdf_bytes).contains("MediaBox"),
        "the trim size is the media box"
    );
    assert!(pdf["callouts"].as_u64().unwrap_or_default() >= 1);

    println!(
        "BENCHMARK stage1_production_drawing_sheet: views={:?}, annotations={}, dxf_bytes={}, svg_bytes={}, pdf_bytes={}",
        names, annotation["index"], dxf["bytes"], svg["bytes"], pdf["bytes"]
    );
}
