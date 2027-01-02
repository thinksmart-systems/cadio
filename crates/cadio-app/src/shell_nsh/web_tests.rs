use super::*;
use crate::shell_nsh::state::Workbench;

#[test]
fn embedded_examples_load_motor_plate_and_two_plates_without_disk() {
    let mut wb = Workbench::at_start();
    let title = open_embedded_example(&mut wb, "motor_plate").expect("load motor_plate");
    assert_eq!(title, "Motor plate");
    assert!(!wb.start);
    assert_eq!(wb.session().features().len(), 1);
    assert!(
        wb.session()
            .computed_features()
            .iter()
            .any(|f| f.body.is_some()),
        "embedded motor_plate must materialize its drilled plate body"
    );
    assert_eq!(wb.session().evaluated_parameters().get("bore"), Some(&21.0));

    let mut step_wb = Workbench::at_start();
    let step_title = open_embedded_example(&mut step_wb, "two_plates").expect("load two_plates");
    assert_eq!(step_title, "Two plates");
    assert!(!step_wb.start);
    assert!(
        step_wb
            .session()
            .computed_features()
            .iter()
            .any(|f| f.body.is_some()),
        "embedded STEP assembly must materialize visible bodies"
    );
}

#[test]
fn in_memory_exports_serialize_cadio_step_stl_3mf_glb_and_svg() {
    let mut wb = Workbench::at_start();
    open_embedded_example(&mut wb, "motor_plate").expect("load motor_plate");

    let cadio = export_session_download(wb.session(), WebExportFormat::Cadio).expect("cadio");
    assert_eq!(cadio.encoding, "utf8");
    assert!(cadio.filename.ends_with(".cadio"));
    assert!(cadio.data.contains("# cadio-document"));

    let step = export_session_download(wb.session(), WebExportFormat::Step).expect("step");
    assert_eq!(step.encoding, "utf8");
    assert!(step.filename.ends_with(".step"));
    assert!(step.data.contains("ISO-10303-21;"));

    let stl = export_session_download(wb.session(), WebExportFormat::Stl).expect("stl");
    assert_eq!(stl.encoding, "utf8");
    assert!(stl.filename.ends_with(".stl"));
    assert!(stl.data.contains("facet normal"));

    let threemf = export_session_download(wb.session(), WebExportFormat::ThreeMf).expect("3mf");
    assert_eq!(threemf.encoding, "base64");
    assert!(threemf.filename.ends_with(".3mf"));
    let decoded_3mf = crate::agent::decode_base64(&threemf.data).expect("valid 3mf base64");
    assert_eq!(decoded_3mf.len(), threemf.byte_len);
    assert!(decoded_3mf.starts_with(b"PK\x03\x04"));

    let glb = export_session_download(wb.session(), WebExportFormat::Glb).expect("glb");
    assert_eq!(glb.encoding, "base64");
    assert!(glb.filename.ends_with(".glb"));
    let decoded_glb = crate::agent::decode_base64(&glb.data).expect("valid glb base64");
    assert_eq!(decoded_glb.len(), glb.byte_len);
    assert!(decoded_glb.starts_with(b"glTF"));

    let svg = export_session_download(wb.session(), WebExportFormat::Svg).expect("svg");
    assert_eq!(svg.encoding, "utf8");
    assert!(svg.filename.ends_with(".svg"));
    assert!(svg.data.contains("<svg"));

    let dxf = export_session_download(wb.session(), WebExportFormat::Dxf).expect("dxf");
    assert_eq!(dxf.encoding, "utf8");
    assert!(dxf.filename.ends_with(".dxf"));
    assert!(dxf.data.contains("SECTION"));

    let pdf = export_session_download(wb.session(), WebExportFormat::Pdf).expect("pdf");
    assert_eq!(pdf.encoding, "base64");
    assert!(pdf.filename.ends_with(".pdf"));
    let decoded_pdf = crate::agent::decode_base64(&pdf.data).expect("valid pdf base64");
    assert_eq!(decoded_pdf.len(), pdf.byte_len);
    assert!(decoded_pdf.starts_with(b"%PDF-"));
}

#[test]
fn in_memory_step_part_and_assembly_imports_survive_cadio_download_replay_and_edits() {
    // 1. Standalone STEP solid: import in memory, add a follow-up edit, download `.cadio`,
    //    and replay into a brand-new workbench with zero filesystem access.
    let mut seed = Workbench::at_start();
    open_embedded_example(&mut seed, "motor_plate").expect("seed motor_plate");
    let single_step =
        export_session_download(seed.session(), WebExportFormat::Step).expect("export step");

    let mut wb = Workbench::at_start();
    open_in_memory_text(&mut wb, "uploaded_part.step", &single_step.data)
        .expect("open standalone STEP from memory");
    assert_eq!(wb.session().features().len(), 1);
    let imported_id = wb.session().features()[0].id.clone();
    wb.call("doc.place", json!({ "id": imported_id, "x": 12.0 }))
        .expect("place imported STEP feature");

    let downloaded_cadio =
        export_session_download(wb.session(), WebExportFormat::Cadio).expect("save .cadio");
    assert!(
        downloaded_cadio.data.contains("doc.import_step"),
        "downloaded .cadio must record the in-memory STEP import"
    );
    assert!(
        downloaded_cadio.data.contains("doc.place"),
        "downloaded .cadio must retain subsequent edits referencing the imported feature"
    );

    let mut replayed = Workbench::at_start();
    open_in_memory_text(&mut replayed, "uploaded_part.cadio", &downloaded_cadio.data)
        .expect("replay .cadio containing in-memory STEP part without disk");
    assert_eq!(replayed.session().features().len(), 1);
    let replayed_feat = &replayed.session().computed_features()[0];
    assert!(
        replayed_feat.body.is_some(),
        "replayed in-memory STEP part must materialize geometry"
    );
    assert!(
        (replayed_feat.placement.x - 12.0).abs() < 1e-4,
        "follow-up edit on imported STEP part must replay cleanly"
    );

    // 2. Multi-part STEP assembly (`two_plates`): download `.cadio` and replay without disk.
    let mut asm_wb = Workbench::at_start();
    open_embedded_example(&mut asm_wb, "two_plates").expect("open two_plates assembly");
    let asm_visible_before = asm_wb
        .session()
        .computed_features()
        .iter()
        .filter(|f| !f.hidden && !f.suppressed && f.body.is_some())
        .count();
    assert!(asm_visible_before >= 2);
    let asm_cadio = export_session_download(asm_wb.session(), WebExportFormat::Cadio)
        .expect("save assembly .cadio");
    assert!(asm_cadio.data.contains("doc.import_assembly"));

    let mut asm_replayed = Workbench::at_start();
    open_in_memory_text(&mut asm_replayed, "two_plates.cadio", &asm_cadio.data)
        .expect("replay .cadio containing in-memory STEP assembly without disk");
    let asm_visible_after = asm_replayed
        .session()
        .computed_features()
        .iter()
        .filter(|f| !f.hidden && !f.suppressed && f.body.is_some())
        .count();
    assert_eq!(asm_visible_after, asm_visible_before);
}

#[test]
fn opening_browser_step_or_example_preserves_edited_active_tab_and_undo_history() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({ "width": 30.0, "height": 20.0, "above": 5.0, "below": 5.0, "name": "KeepMe" }),
    )
    .expect("create edited body");
    wb.call("doc.place", json!({ "id": "f1", "x": 5.0 }))
        .expect("add undoable edit");
    let original_tab_count = wb.tabs().tabs.len();
    let original_undo = wb.session().undo_depth();
    assert_eq!(original_tab_count, 1);
    assert!(original_undo >= 2);

    // Opening an invalid STEP payload must refuse cleanly without touching the active tab or
    // leaking a blank tab.
    assert!(open_in_memory_text(&mut wb, "broken.step", "not valid step").is_err());
    assert_eq!(wb.tabs().tabs.len(), 1);
    assert_eq!(wb.session().features()[0].name, "KeepMe");
    assert_eq!(wb.session().undo_depth(), original_undo);

    // Opening a valid browser STEP assembly opens a new tab and keeps tab 0 + its undo intact.
    open_embedded_example(&mut wb, "two_plates").expect("open two_plates in new tab");
    assert_eq!(wb.tabs().tabs.len(), 2);
    assert_eq!(wb.tabs().active, 1);

    // Opening a `.cadio` example also opens a new tab instead of clobbering the active tab.
    open_embedded_example(&mut wb, "motor_plate").expect("open motor_plate in new tab");
    assert_eq!(wb.tabs().tabs.len(), 3);
    assert_eq!(wb.tabs().active, 2);

    // Switching back to tab 0 proves the edited document and its undo history survived intact.
    wb.call("ui.switch_tab", json!({ "index": 0 }))
        .expect("switch back to tab 0");
    assert_eq!(wb.session().features().len(), 1);
    assert_eq!(wb.session().features()[0].name, "KeepMe");
    assert_eq!(wb.session().undo_depth(), original_undo);
}

#[test]
fn visible_export_menu_items_route_to_in_memory_browser_downloads() {
    let mut wb = Workbench::at_start();
    open_embedded_example(&mut wb, "motor_plate").expect("load motor_plate");

    // Every visible Export menu item in the Focus top bar + glTF must map to an in-memory
    // browser download payload with valid format signatures.
    for &cmd in crate::ribbon::EXPORT_MENU_ITEMS
        .iter()
        .chain(std::iter::once(&"doc.export_gltf"))
    {
        let payload = try_web_export_command(&mut wb, cmd, &json!({}))
            .unwrap_or_else(|| panic!("expected web download route for {cmd}"))
            .unwrap_or_else(|err| panic!("web export failed for {cmd}: {err}"));
        assert!(payload.byte_len > 0, "{cmd} emitted empty payload");
        assert!(
            wb.status.contains(&payload.filename),
            "status should report exported filename for {cmd}"
        );
    }

    // Non-export commands must not be intercepted.
    assert!(try_web_export_command(&mut wb, "doc.create_body", &json!({})).is_none());

    // Empty documents refuse export cleanly and populate workbench.status.
    let mut empty = Workbench::new();
    let err = try_web_export_command(&mut empty, "doc.export_step", &json!({}))
        .expect("intercept doc.export_step")
        .expect_err("empty document cannot export STEP");
    assert!(err.to_string().contains("no visible body"));
    assert!(empty.status.contains("no visible body"));
}

#[test]
fn host_events_dispatch_examples_in_memory_rust_dsl_exports_and_theme() {
    let mut wb = Workbench::at_start();

    assert!(
        handle_web_host_event(&mut wb, "cadio.open_example", &json!({ "id": "l_bracket" }))
            .expect("open l_bracket")
            .is_none()
    );
    assert!(!wb.start);

    let dl = handle_web_host_event(&mut wb, "cadio.export", &json!({ "format": "step" }))
        .expect("export step")
        .expect("download payload");
    assert!(dl.filename.ends_with(".step"));
    assert!(dl.data.contains("ISO-10303-21;"));

    let rust_dsl = "\
use cadio_design::prelude::*;

pub fn bracket() -> Part {
    Part::new(\"bracket\")
        .box_(\"body\", 20.0.mm(), 10.0.mm(), 5.0.mm(), 5.0.mm())
}
";
    handle_web_host_event(
        &mut wb,
        "cadio.open_text",
        &json!({ "filename": "bracket.rs", "text": rust_dsl }),
    )
    .expect("open rust dsl");
    let saved_rs = handle_web_host_event(&mut wb, "cadio.export", &json!({ "format": "source" }))
        .expect("export unmodified rust source")
        .expect("download payload");
    assert!(saved_rs.filename.ends_with(".rs"));
    assert!(saved_rs.data.contains("Part::new(\"bracket\")"));

    let saved_cadio = handle_web_host_event(&mut wb, "cadio.export", &json!({ "format": "cadio" }))
        .expect("explicit cadio export always emits .cadio")
        .expect("download payload");
    assert!(saved_cadio.filename.ends_with(".cadio"));
    assert!(saved_cadio.data.contains("# cadio-document"));

    handle_web_host_event(&mut wb, "cadio.theme", &json!({ "dark": false }))
        .expect("switch to light theme");
    assert!(!wb.dark);
    assert!(!wb.follow_system);
}

#[test]
fn rust_backed_session_download_preserves_ui_material_edits_and_refuses_lossy_rs() {
    let rust_dsl = "\
use cadio_design::prelude::*;

pub fn bracket() -> Part {
    Part::new(\"bracket\")
        .box_(\"body\", 20.0.mm(), 10.0.mm(), 5.0.mm(), 5.0.mm())
}
";
    let mut wb = Workbench::at_start();
    open_in_memory_text(&mut wb, "bracket.rs", rust_dsl).expect("open rust dsl");
    let body_id = wb.session().features()[0].id.clone();

    // Assign a per-body material through the UI command (`view.material`), which keeps
    // `authored_rust_source` populated even though the source no longer reflects the edit.
    wb.call(
        "view.material",
        json!({ "entity": body_id, "material": "Copper" }),
    )
    .expect("assign Copper material to body");
    assert!(wb.session().authored_rust_source().is_some());

    // Explicit `.rs` export must refuse the lossy save (matching native `doc.save`).
    let rs_err = export_session_download(wb.session(), WebExportFormat::Rust)
        .expect_err("lossy .rs export must be refused after UI material edit");
    assert!(rs_err.contains("material edits"));

    // Auto-save (`Source`) and explicit `Cadio` must both fall back to / emit the complete
    // `.cadio` document preserving the material assignment across reload.
    for format in [WebExportFormat::Source, WebExportFormat::Cadio] {
        let dl = export_session_download(wb.session(), format).expect("lossless .cadio");
        assert!(dl.filename.ends_with(".cadio"));
        assert!(dl.data.contains("# cadio-document"));
        let mut reloaded = Workbench::at_start();
        open_in_memory_text(&mut reloaded, &dl.filename, &dl.data).expect("reload saved .cadio");
        assert_eq!(
            reloaded
                .session()
                .entity_materials()
                .get(&body_id)
                .map(String::as_str),
            Some("copper")
        );
    }
}

#[test]
fn nested_occurrence_exports_resolve_leaf_geometry_and_composed_placement() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "above": 5.0, "below": 5.0, "name": "Leaf" }),
    )
    .expect("create leaf body");
    let leaf_id = wb.session().features()[0].id.clone();

    // Place first-level occurrence `occ1` of `leaf` at x=30 (which hides `leaf`).
    wb.call(
        "doc.occurrence",
        json!({ "definition": leaf_id, "x": 30.0 }),
    )
    .expect("create first occurrence");
    let occ1_id = wb.session().features()[1].id.clone();

    // Place nested occurrence `occ2` referencing `occ1` at x=40 (which hides `occ1`),
    // leaving ONLY the nested occurrence visible with `body == None` and composed x=70.
    wb.call(
        "doc.occurrence",
        json!({ "definition": occ1_id, "x": 40.0 }),
    )
    .expect("create nested occurrence");
    let occ2 = &wb.session().computed_features()[2];
    assert!(!occ2.hidden);
    assert!(
        occ2.body.is_none(),
        "nested occurrence must have body == None to exercise occurrence resolution"
    );

    for format in [
        WebExportFormat::Step,
        WebExportFormat::Stl,
        WebExportFormat::ThreeMf,
        WebExportFormat::Glb,
        WebExportFormat::Dxf,
        WebExportFormat::Svg,
        WebExportFormat::Pdf,
    ] {
        let dl = export_session_download(wb.session(), format)
            .unwrap_or_else(|err| panic!("nested occurrence export failed for {format:?}: {err}"));
        assert!(dl.byte_len > 0);
        if format == WebExportFormat::Stl {
            // Leaf box spans x in [-10, 10]; composed translation (30 + 40 = 70) shifts vertices
            // into [60, 80].
            let max_x = dl
                .data
                .lines()
                .filter_map(|line| {
                    let rest = line.trim().strip_prefix("vertex ")?;
                    rest.split_whitespace().next()?.parse::<f64>().ok()
                })
                .fold(f64::NEG_INFINITY, f64::max);
            assert!(
                (max_x - 80.0).abs() < 1e-3,
                "expected composed world max_x ~ 80.0 for nested occurrence, got {max_x}"
            );
        }
    }
}

#[test]
fn browser_export_honors_section_view_target_id_and_binary_params() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({ "width": 40.0, "height": 20.0, "above": 5.0, "below": 5.0, "name": "BodyA" }),
    )
    .expect("create BodyA");
    wb.call(
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 3.0, "below": 3.0, "name": "BodyB" }),
    )
    .expect("create BodyB");
    let body_a = wb.session().features()[0].id.clone();
    let body_b = wb.session().features()[1].id.clone();

    // 1. PDF export honors `include_section: true` and title block overrides (matching drawing bar).
    let pdf_plain = try_web_export_command(&mut wb, "doc.export_pdf", &json!({}))
        .expect("route pdf")
        .expect("plain pdf");
    let pdf_section = try_web_export_command(
        &mut wb,
        "doc.export_pdf",
        &json!({ "include_section": true, "title": "CUSTOM-REV-B" }),
    )
    .expect("route section pdf")
    .expect("section pdf");
    let plain_bytes = crate::agent::decode_base64(&pdf_plain.data).expect("decode plain pdf");
    let section_bytes = crate::agent::decode_base64(&pdf_section.data).expect("decode section pdf");
    assert_ne!(
        plain_bytes, section_bytes,
        "include_section and title override must alter exported PDF drawing"
    );
    let plain_str = String::from_utf8_lossy(&plain_bytes);
    let section_str = String::from_utf8_lossy(&section_bytes);
    assert!(
        !plain_str.contains("(SECTION) Tj"),
        "plain PDF without include_section must omit the SECTION view"
    );
    assert!(
        section_str.contains("(SECTION) Tj"),
        "PDF with include_section=true must emit the SECTION view"
    );
    assert!(
        section_str.contains("CUSTOM-REV-B"),
        "PDF must honor title block override"
    );

    // 2. SVG / DXF honor `view` and `sheet` parameters.
    let svg_top = try_web_export_command(&mut wb, "doc.export_svg", &json!({ "view": "top" }))
        .expect("route svg top")
        .expect("svg top");
    let svg_sheet = try_web_export_command(&mut wb, "doc.export_svg", &json!({ "sheet": true }))
        .expect("route svg sheet")
        .expect("svg sheet");
    assert_ne!(svg_top.data, svg_sheet.data);
    assert!(svg_top.data.contains("<svg"));
    assert!(svg_sheet.data.contains("<svg"));

    // Invalid view parameter must refuse explicitly.
    let bad_view = try_web_export_command(&mut wb, "doc.export_svg", &json!({ "view": "skewed" }))
        .expect("route svg bad view")
        .expect_err("unknown projection view must refuse");
    assert!(bad_view.to_string().contains("skewed"));

    // 3. Target `id` exports only the named body (and missing id refuses).
    let stl_a = try_web_export_command(&mut wb, "doc.export_stl", &json!({ "id": body_a }))
        .expect("route stl body_a")
        .expect("stl body_a");
    let stl_b = try_web_export_command(&mut wb, "doc.export_stl", &json!({ "id": body_b }))
        .expect("route stl body_b")
        .expect("stl body_b");
    assert_ne!(stl_a.data, stl_b.data);
    assert!(
        try_web_export_command(&mut wb, "doc.export_step", &json!({ "id": "missing_body" }))
            .expect("route step missing")
            .is_err()
    );

    // 4. `binary: true` emits valid binary STL (84 + 50*N bytes); `binary: false` on glTF emits JSON `.gltf`.
    let bin_stl = try_web_export_command(&mut wb, "doc.export_stl", &json!({ "binary": true }))
        .expect("route binary stl")
        .expect("binary stl");
    assert_eq!(bin_stl.encoding, "base64");
    let bin_bytes = crate::agent::decode_base64(&bin_stl.data).expect("decode binary stl");
    assert!(bin_bytes.starts_with(b"Cadio binary STL unit: mm"));
    assert!(bin_bytes.len() > 84 && (bin_bytes.len() - 84).is_multiple_of(50));

    let gltf_json = try_web_export_command(&mut wb, "doc.export_gltf", &json!({ "binary": false }))
        .expect("route json gltf")
        .expect("json gltf");
    assert_eq!(gltf_json.encoding, "utf8");
    assert!(gltf_json.filename.ends_with(".gltf"));
    assert!(gltf_json.data.contains("\"asset\""));
}

#[test]
fn browser_svg_dxf_and_pdf_exports_preserve_weld_annotations() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({ "width": 50.0, "height": 30.0, "above": 5.0, "below": 5.0, "name": "Plate" }),
    )
    .expect("create Plate");
    let body_id = wb.session().features()[0].id.clone();

    let svg_before = export_session_download(wb.session(), WebExportFormat::Svg).expect("svg");
    let pdf_before = export_session_download(wb.session(), WebExportFormat::Pdf).expect("pdf");

    wb.call(
        "doc.weld_callout",
        json!({
            "standard": "aws_a24",
            "kind": "fillet",
            "size_mm": 6.0,
            "target_bodies": [body_id],
            "anchor_edge": "plate_weld"
        }),
    )
    .expect("attach weld callout");

    // Default SVG sheet + explicit `sheet: true` + single-view SVG must include `<g id="weld-symbols"`
    // and the AWS A2.4 weld callout label + leg size.
    let svg_after = export_session_download(wb.session(), WebExportFormat::Svg).expect("svg");
    assert_ne!(svg_after.data, svg_before.data);
    assert!(
        svg_after.data.contains("<g id=\"weld-symbols\"")
            && svg_after.data.contains("AWS A2.4 (plate_weld)")
            && svg_after.data.contains(">6</text>"),
        "browser SVG drawing must preserve weld callout annotations"
    );

    let svg_sheet = try_web_export_command(&mut wb, "doc.export_svg", &json!({ "sheet": true }))
        .expect("route svg sheet")
        .expect("svg sheet with welds");
    assert!(
        svg_sheet.data.contains("<g id=\"weld-symbols\"")
            && svg_sheet.data.contains("AWS A2.4 (plate_weld)")
            && svg_sheet.data.contains(">6</text>"),
        "browser SVG sheet export must preserve weld callout annotations"
    );

    let svg_front = try_web_export_command(&mut wb, "doc.export_svg", &json!({ "view": "front" }))
        .expect("route svg front")
        .expect("svg front with welds");
    assert!(
        svg_front.data.contains("<g id=\"weld-symbols\"")
            && svg_front.data.contains("AWS A2.4 (plate_weld)")
            && svg_front.data.contains(">6</text>"),
        "browser single-view SVG export must preserve weld callout annotations"
    );

    // Annotated PDF drawing must include the weld symbol annotation.
    let pdf_after = export_session_download(wb.session(), WebExportFormat::Pdf).expect("pdf");
    assert_ne!(pdf_after.data, pdf_before.data);
    let pdf_bytes = crate::agent::decode_base64(&pdf_after.data).expect("decode pdf");
    let pdf_text = String::from_utf8_lossy(&pdf_bytes);
    assert!(
        pdf_text.contains("(AWS A2.4 \\(plate_weld\\)) Tj") && pdf_text.contains("(6) Tj"),
        "annotated browser PDF drawing must preserve weld callout annotations"
    );
}

#[test]
fn browser_step_export_preserves_semantic_pmi_on_parts_and_refuses_annotated_assemblies() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({ "width": 50.0, "height": 30.0, "above": 5.0, "below": 5.0, "name": "DatumPlate" }),
    )
    .expect("create DatumPlate");
    let body_id = wb.session().features()[0].id.clone();
    let face_id = wb.session().computed_features()[0]
        .body
        .as_ref()
        .expect("plate body")
        .shells[0]
        .faces[0]
        .id
        .value();

    wb.call(
        "doc.add_datum_feature",
        json!({
            "id": "datum_a",
            "label": "A",
            "body_id": body_id,
            "face_id": face_id,
            "datum_kind": "plane"
        }),
    )
    .expect("add datum feature");
    wb.call(
        "doc.add_fcf",
        json!({
            "id": "fcf_flat",
            "characteristic": { "kind": "flatness" },
            "tolerance_mm": 0.05,
            "body_id": body_id,
            "face_id": face_id
        }),
    )
    .expect("add flatness FCF");

    // 1. Single-part browser STEP download preserves semantic AP242 PMI and round-trips in memory.
    let step_dl = export_session_download(wb.session(), WebExportFormat::Step)
        .expect("single-part annotated STEP export");
    assert!(step_dl.data.contains("DATUM_FEATURE"));
    assert!(step_dl.data.contains("FLATNESS_TOLERANCE"));

    let mut reloaded = Workbench::at_start();
    open_in_memory_text(&mut reloaded, "datum_plate.step", &step_dl.data)
        .expect("re-import annotated STEP from memory");
    assert!(
        !reloaded.session().pmi_model().is_empty(),
        "re-imported browser STEP part must restore semantic PMI annotations"
    );

    // 2. Multi-body assembly STEP export refuses rather than silently dropping PMI, while
    //    targeting the annotated part with `id` still succeeds with PMI intact.
    wb.call(
        "doc.create_body",
        json!({ "width": 15.0, "height": 15.0, "above": 4.0, "below": 4.0, "name": "SecondPart" }),
    )
    .expect("create SecondPart");
    let asm_err = export_session_download(wb.session(), WebExportFormat::Step)
        .expect_err("annotated assembly STEP export must refuse rather than drop PMI");
    assert!(asm_err.contains("semantic MBD/PMI"));

    let scoped_step = try_web_export_command(&mut wb, "doc.export_step", &json!({ "id": body_id }))
        .expect("route scoped doc.export_step")
        .expect("scoped single-part STEP export with PMI");
    assert!(scoped_step.data.contains("DATUM_FEATURE"));
    assert!(scoped_step.data.contains("FLATNESS_TOLERANCE"));
}

#[test]
fn browser_step_export_preserves_occurrence_quantities_across_roundtrip() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({ "width": 16.0, "height": 12.0, "above": 4.0, "below": 4.0, "name": "Spacer" }),
    )
    .expect("create Spacer");
    let leaf_id = wb.session().features()[0].id.clone();

    // First-level occurrence with quantity=3, nested inside an occurrence with quantity=2 -> 6 physical copies.
    wb.call(
        "doc.occurrence",
        json!({ "definition": leaf_id, "x": 20.0, "quantity": 3 }),
    )
    .expect("create quantity=3 occurrence");
    let occ1_id = wb.session().features()[1].id.clone();
    wb.call(
        "doc.occurrence",
        json!({ "definition": occ1_id, "x": 10.0, "quantity": 2 }),
    )
    .expect("create nested quantity=2 occurrence");

    let step_dl = export_session_download(wb.session(), WebExportFormat::Step)
        .expect("export quantity-aware STEP assembly");
    let parsed = cadio_exchange::step::parse_assembly(&step_dl.data)
        .expect("re-parse exported STEP assembly");
    assert_eq!(
        parsed.instances.len(),
        6,
        "composed occurrence quantity (3 * 2 = 6) must survive browser STEP roundtrip"
    );
}

#[test]
fn browser_3mf_export_carries_assigned_entity_and_view_colors() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({ "width": 20.0, "height": 15.0, "above": 5.0, "below": 5.0, "name": "CopperBlock" }),
    )
    .expect("create CopperBlock");
    let body_a = wb.session().features()[0].id.clone();
    wb.call(
        "doc.create_body",
        json!({ "width": 14.0, "height": 14.0, "above": 4.0, "below": 4.0, "name": "BrassBlock" }),
    )
    .expect("create BrassBlock");
    let body_b = wb.session().features()[1].id.clone();

    wb.call(
        "view.material",
        json!({ "entity": body_a, "material": "Copper" }),
    )
    .expect("assign Copper");
    wb.call(
        "view.material",
        json!({ "entity": body_b, "material": "Slate" }),
    )
    .expect("assign Slate");

    let dl = export_session_download(wb.session(), WebExportFormat::ThreeMf)
        .expect("export colored 3MF");
    let decoded = crate::agent::decode_base64(&dl.data).expect("decode 3MF base64");
    let model = cadio_exchange::read_3mf_bytes(&decoded).expect("parse exported 3MF");
    assert_eq!(model.objects.len(), 2);
    let colors: Vec<[u8; 3]> = model
        .objects
        .iter()
        .map(|obj| {
            obj.color_srgb
                .expect("assigned material color must be preserved in browser 3MF export")
        })
        .collect();
    assert_ne!(
        colors[0], colors[1],
        "Copper and Brass bodies must emit distinct sRGB colors in 3MF"
    );
}

#[test]
fn browser_step_export_applies_standalone_body_placement() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "above": 5.0, "below": 5.0, "name": "Shifted" }),
    )
    .expect("create Shifted");
    let body_id = wb.session().features()[0].id.clone();
    wb.call("doc.place", json!({ "id": body_id, "x": 50.0 }))
        .expect("translate standalone body to x=50");

    let step_dl = export_session_download(wb.session(), WebExportFormat::Step)
        .expect("export shifted standalone STEP");
    let (body, _) = cadio_exchange::step::parse_step_with_report(&step_dl.data)
        .expect("parse shifted standalone STEP");
    let min_x = body
        .vertices
        .iter()
        .map(|v| v.point.x)
        .fold(f64::INFINITY, f64::min);
    let max_x = body
        .vertices
        .iter()
        .map(|v| v.point.x)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (min_x - 40.0).abs() < 1e-3 && (max_x - 60.0).abs() < 1e-3,
        "standalone STEP export must apply doc.place transform (expected [40, 60], got [{min_x}, {max_x}])"
    );

    // Explicit `id` STEP export must likewise preserve the body's placement and composed nested
    // occurrence placement.
    let named_step = try_web_export_command(&mut wb, "doc.export_step", &json!({ "id": body_id }))
        .expect("route named doc.export_step")
        .expect("export named shifted STEP");
    let (named_body, _) = cadio_exchange::step::parse_step_with_report(&named_step.data)
        .expect("parse named shifted STEP");
    let named_min_x = named_body
        .vertices
        .iter()
        .map(|v| v.point.x)
        .fold(f64::INFINITY, f64::min);
    let named_max_x = named_body
        .vertices
        .iter()
        .map(|v| v.point.x)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (named_min_x - 40.0).abs() < 1e-3 && (named_max_x - 60.0).abs() < 1e-3,
        "named STEP export must apply placement (expected [40, 60], got [{named_min_x}, {named_max_x}])"
    );

    wb.call(
        "doc.occurrence",
        json!({ "definition": body_id, "x": 15.0 }),
    )
    .expect("place occurrence at x=15");
    let occ1 = wb.session().features()[1].id.clone();
    wb.call("doc.occurrence", json!({ "definition": occ1, "x": 25.0 }))
        .expect("place nested occurrence at x=25 (composed x=40)");
    let occ2 = wb.session().features()[2].id.clone();
    let occ_step = try_web_export_command(&mut wb, "doc.export_step", &json!({ "id": occ2 }))
        .expect("route nested occ doc.export_step")
        .expect("export named nested occurrence STEP");
    let (occ_body, _) = cadio_exchange::step::parse_step_with_report(&occ_step.data)
        .expect("parse named nested occurrence STEP");
    let occ_min_x = occ_body
        .vertices
        .iter()
        .map(|v| v.point.x)
        .fold(f64::INFINITY, f64::min);
    let occ_max_x = occ_body
        .vertices
        .iter()
        .map(|v| v.point.x)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (occ_min_x - 30.0).abs() < 1e-3 && (occ_max_x - 50.0).abs() < 1e-3,
        "named nested occurrence STEP export must apply composed placement (expected [30, 50], got [{occ_min_x}, {occ_max_x}])"
    );
}

#[test]
fn browser_drawing_sheet_export_serializes_authored_production_sheet_without_disk() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({ "width": 60.0, "height": 30.0, "above": 5.0, "below": 5.0, "name": "Bracket" }),
    )
    .expect("create Bracket");
    let body_id = wb.session().features()[0].id.clone();
    let edge_id = wb.session().computed_features()[0]
        .body
        .as_ref()
        .expect("body")
        .edges[0]
        .id
        .value();

    wb.call(
        "doc.create_drawing_sheet",
        json!({ "name": "prod_sheet", "size": "a3" }),
    )
    .expect("create production sheet");
    wb.call(
        "doc.add_drawing_view",
        json!({
            "sheet": "prod_sheet",
            "view": "front",
            "kind": "orthographic",
            "direction": "front",
            "origin_mm": [80.0, 120.0]
        }),
    )
    .expect("add front view");
    wb.call(
        "doc.add_drawing_annotation",
        json!({
            "sheet": "prod_sheet",
            "view": "front",
            "kind": "linear",
            "body": body_id,
            "entity_id": edge_id,
            "start_mm": [-30.0, 0.0],
            "end_mm": [30.0, 0.0],
            "tolerance": "symmetric",
            "plus_minus": 0.05,
            "datums": ["A"]
        }),
    )
    .expect("add annotated dimension to production sheet");
    assert!(
        wb.session().path().is_none(),
        "unsaved browser document has no disk path"
    );

    let svg = try_web_export_command(
        &mut wb,
        "doc.export_drawing_sheet",
        &json!({ "sheet": "prod_sheet", "path": "prod_sheet.svg" }),
    )
    .expect("route doc.export_drawing_sheet svg")
    .expect("export authored sheet svg");
    assert_eq!(svg.filename, "prod_sheet.svg");
    assert!(svg.data.contains("<svg"));
    assert!(svg.data.contains("0.05"));

    let pdf = try_web_export_command(
        &mut wb,
        "doc.export_drawing_sheet",
        &json!({ "sheet": "prod_sheet", "path": "prod_sheet.pdf" }),
    )
    .expect("route doc.export_drawing_sheet pdf")
    .expect("export authored sheet pdf");
    assert_eq!(pdf.filename, "prod_sheet.pdf");
    let pdf_bytes = crate::agent::decode_base64(&pdf.data).expect("decode sheet pdf");
    assert!(pdf_bytes.starts_with(b"%PDF-"));
    assert!(String::from_utf8_lossy(&pdf_bytes).contains("0.05"));

    let dxf = try_web_export_command(
        &mut wb,
        "doc.export_drawing_sheet",
        &json!({ "sheet": "prod_sheet", "path": "prod_sheet.dxf" }),
    )
    .expect("route doc.export_drawing_sheet dxf")
    .expect("export authored sheet dxf");
    assert_eq!(dxf.filename, "prod_sheet.dxf");
    assert!(dxf.data.contains("SECTION"));
}

#[test]
fn browser_gltf_export_deduplicates_meshes_across_repeated_occurrences() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({ "width": 12.0, "height": 12.0, "above": 4.0, "below": 4.0, "name": "Fastener" }),
    )
    .expect("create Fastener");
    let def_id = wb.session().features()[0].id.clone();
    for x in [0.0, 20.0, 40.0] {
        wb.call("doc.occurrence", json!({ "definition": def_id, "x": x }))
            .expect("place repeated occurrence");
    }

    let gltf = try_web_export_command(&mut wb, "doc.export_gltf", &json!({ "binary": false }))
        .expect("route doc.export_gltf")
        .expect("export glTF JSON");
    let parsed: serde_json::Value =
        serde_json::from_str(&gltf.data).expect("valid glTF 2.0 JSON payload");
    let meshes = parsed["meshes"].as_array().expect("glTF meshes array");
    let nodes = parsed["nodes"].as_array().expect("glTF nodes array");
    assert_eq!(
        meshes.len(),
        1,
        "repeated occurrences of the same definition must share a single glTF mesh"
    );
    assert_eq!(
        nodes.len(),
        3,
        "all 3 occurrence placements must be emitted as nodes referencing mesh 0"
    );
    assert!(nodes.iter().all(|node| node["mesh"].as_u64() == Some(0)));
}

#[test]
fn browser_section_clip_picking_ignores_clipped_faces_and_selects_exposed_geometry() {
    let mut wb = Workbench::new();
    wb.call(
        "doc.create_body",
        json!({ "width": 20.0, "height": 20.0, "above": 10.0, "below": 10.0, "name": "Cube" }),
    )
    .expect("create Cube spanning z in [-10, 10]");
    wb.session_mut().view_mut().set_viewport(800.0, 600.0);
    wb.session_mut().view_mut().camera_mut().set_z_up(true);
    wb.call("view.named", json!({ "name": "top" }))
        .expect("frame from +Z looking down -Z");

    let center = wb
        .session()
        .view()
        .camera()
        .project(
            cadio_viewer::Vec3::new(0.0, 0.0, 0.0),
            wb.session().view().viewport(),
        )
        .expect("project cube center")
        .screen;

    // Without section clipping, clicking the center selects the top face (z = +10).
    wb.call(
        "select.at",
        json!({ "x": center.x, "y": center.y, "additive": false }),
    )
    .expect("unclipped select.at");
    let unclipped_pick = wb
        .session()
        .view()
        .selection()
        .picks()
        .first()
        .cloned()
        .expect("unclipped click must pick top face");
    let top_frame = wb
        .session()
        .selected_planar_face(None)
        .expect("top face planar frame");
    assert!(
        top_frame.centroid.z > 9.0,
        "unclipped pick from +Z must hit z=+10 face (got z={})",
        top_frame.centroid.z
    );

    // Enable live section clipping at Z = 0 (discards z > 0, keeping z <= 0).
    wb.call(
        "view.section",
        json!({ "enabled": true, "axis": "z", "offset": 0.0, "flip": false }),
    )
    .expect("enable Z=0 section clip");

    // Hover and click at the exact same screen point must ignore the clipped top face (z = +10)
    // and resolve the exposed interior bottom face (z = -10).
    wb.call("select.hover", json!({ "x": center.x, "y": center.y }))
        .expect("clipped select.hover");
    let hovered = wb
        .session()
        .view()
        .selection()
        .preselect()
        .cloned()
        .expect("clipped hover must preselect exposed interior face");
    assert_ne!(
        hovered.index, unclipped_pick.index,
        "clipped hover must not preselect the clipped-away top face"
    );

    wb.call(
        "select.at",
        json!({ "x": center.x, "y": center.y, "additive": false }),
    )
    .expect("clipped select.at");
    let clipped_pick = wb
        .session()
        .view()
        .selection()
        .picks()
        .first()
        .cloned()
        .expect("clipped click must pick exposed bottom face");
    assert_ne!(
        clipped_pick.index, unclipped_pick.index,
        "clipped select.at must not select the clipped-away top face"
    );
    let bottom_frame = wb
        .session()
        .selected_planar_face(None)
        .expect("exposed bottom face planar frame");
    assert!(
        bottom_frame.centroid.z < -9.0,
        "clipped pick from +Z must hit exposed z=-10 face (got z={})",
        bottom_frame.centroid.z
    );

    // Shifting the section plane below the entire cube (offset = -20 -> clips z > -20) removes
    // every face and edge under the pointer; both click and marquee selection must return empty.
    wb.call(
        "view.section",
        json!({ "enabled": true, "axis": "z", "offset": -20.0, "flip": false }),
    )
    .expect("clip entire cube");
    wb.call(
        "select.at",
        json!({ "x": center.x, "y": center.y, "additive": false }),
    )
    .expect("fully clipped select.at");
    assert!(
        wb.session().view().selection().picks().is_empty(),
        "fully clipped geometry must produce no pick"
    );
    assert!(
        wb.session()
            .pick_rect(
                0.0,
                0.0,
                800.0,
                600.0,
                Some(cadio_viewer::MarqueeMode::Crossing)
            )
            .is_empty(),
        "marquee selection must not match fully clipped geometry"
    );

    // Edge picking under an oblique view with Z = 0 clipping must ignore edges at z = +10 while
    // keeping edges at z = -10.
    wb.call(
        "view.section",
        json!({ "enabled": true, "axis": "z", "offset": 0.0, "flip": false }),
    )
    .expect("restore Z=0 clip");
    wb.call("view.named", json!({ "name": "iso" }))
        .expect("switch to isometric view");
    wb.call("select.filter", json!({ "filter": "edges" }))
        .expect("restrict picking to edges");
    let vp = wb.session().view().viewport();
    let cam = *wb.session().view().camera();
    let top_edge_mid = [
        cadio_viewer::Vec3::new(0.0, 10.0, 10.0),
        cadio_viewer::Vec3::new(0.0, -10.0, 10.0),
        cadio_viewer::Vec3::new(10.0, 0.0, 10.0),
        cadio_viewer::Vec3::new(-10.0, 0.0, 10.0),
    ]
    .into_iter()
    .map(|p| cam.project(p, vp).expect("project top edge").screen)
    .min_by(|a, b| a.y.total_cmp(&b.y))
    .expect("topmost clipped edge midpoint");
    let bottom_edge_mid = [
        cadio_viewer::Vec3::new(0.0, 10.0, -10.0),
        cadio_viewer::Vec3::new(0.0, -10.0, -10.0),
        cadio_viewer::Vec3::new(10.0, 0.0, -10.0),
        cadio_viewer::Vec3::new(-10.0, 0.0, -10.0),
    ]
    .into_iter()
    .map(|p| cam.project(p, vp).expect("project bottom edge").screen)
    .max_by(|a, b| a.y.total_cmp(&b.y))
    .expect("bottommost visible edge midpoint");
    assert!(
        wb.session()
            .pick_at(top_edge_mid.x, top_edge_mid.y)
            .is_none(),
        "clipped edge at z=+10 must not be pickable"
    );
    let visible_edge = wb
        .session()
        .pick_at(bottom_edge_mid.x, bottom_edge_mid.y)
        .expect("unclipped edge at z=-10 must remain pickable");
    assert_eq!(visible_edge.kind, cadio_viewer::PickKind::Edge);
}

#[test]
fn url_open_example_supports_gallery_and_bundled_dsl_packages_with_overrides_and_refusals() {
    let mut wb = Workbench::at_start();

    // 1. Gallery `.cadio` example with multiple parameter overrides builds atomically in 1 pass,
    //    auto-opens Focus sliders, and records only the single load (no extra set_parameter undo steps).
    handle_web_host_event(
        &mut wb,
        "cadio.open_example",
        &json!({ "id": "motor_plate", "params": { "bore": 24.0, "thickness": 8.0 } }),
    )
    .expect("open motor_plate with bore + thickness overrides");
    assert!(!wb.start);
    assert_eq!(wb.session().evaluated_parameters().get("bore"), Some(&24.0));
    assert_eq!(
        wb.session().evaluated_parameters().get("thickness"),
        Some(&8.0)
    );
    assert_eq!(wb.session().undo_depth(), 1);
    assert!(
        wb.focus_parameters_open(),
        "parametric ?example= launch must reveal Focus parameter sliders"
    );

    // Invalid override on a gallery example refuses atomically without leaking a tab.
    let tabs_before = wb.tabs().tabs.len();
    let bad_param = handle_web_host_event(
        &mut wb,
        "cadio.open_example",
        &json!({ "id": "motor_plate", "params": { "no_such_param": 12.0 } }),
    );
    assert!(
        bad_param.is_err(),
        "unknown .cadio param override must refuse"
    );
    assert_eq!(
        wb.tabs().tabs.len(),
        tabs_before,
        "failed ?example= override must not leak a blank tab"
    );

    // 2. Bundled `.rs` electromechanical package opens directly via `?example=flange_collar`
    //    with scalar + bool overrides, live Focus sliders, and STEP/3MF/STL export.
    let mut dsl_wb = Workbench::at_start();
    handle_web_host_event(
        &mut dsl_wb,
        "cadio.open_example",
        &json!({
            "id": "flange_collar",
            "params": { "flange_od": 64.0, "keyway": false }
        }),
    )
    .expect("open bundled flange_collar with overrides");
    assert!(!dsl_wb.start);
    assert!(dsl_wb.focus_parameters_open());
    assert!(
        !dsl_wb.session().declared_params().is_empty(),
        "opened .rs package must expose declared #[param(range)] Focus sliders"
    );
    assert!(
        dsl_wb
            .session()
            .computed_features()
            .iter()
            .any(|f| f.body.is_some()),
        "opened flange_collar must materialize 3D B-Rep geometry"
    );

    // STEP, 3MF, and STL exports all work immediately on the URL-opened model.
    for fmt in [
        WebExportFormat::Step,
        WebExportFormat::ThreeMf,
        WebExportFormat::Stl,
    ] {
        let dl = export_session_download(dsl_wb.session(), fmt).unwrap_or_else(|err| {
            panic!("export {fmt:?} failed for URL-opened flange_collar: {err}")
        });
        assert!(dl.byte_len > 0);
    }

    // Violating a bundled `.rs` package `@require` invariant refuses cleanly without mutating tabs.
    let dsl_tabs = dsl_wb.tabs().tabs.len();
    let bad_require = handle_web_host_event(
        &mut dsl_wb,
        "cadio.open_example",
        &json!({
            "id": "flange_collar",
            "params": { "shaft_diameter": 24.0, "collar_od": 28.0 }
        }),
    );
    assert!(
        bad_require.is_err(),
        "@require violation on ?example=flange_collar must refuse cleanly"
    );
    assert_eq!(dsl_wb.tabs().tabs.len(), dsl_tabs);
}

#[test]
fn url_open_share_token_round_trips_js_parity_rs_cadio_and_refuses_corrupt_links() {
    // 1. Cross-codec JS/Rust wire-format parity: tokens generated by `website/public/app/share-link.js`
    //    using browser `CompressionStream('deflate-raw')` decode and open cleanly in Rust.
    let js_example_token = "v1.z.NcghDoAwDEDRu3xdhUD0MqSBDrHCFhCwLLs7iidfJ6P4a0cNR3CUFHbuvqwlwi6EivY_y4bOk5C9PdbQZHH7GB8";
    let mut wb_ex = Workbench::at_start();
    handle_web_host_event(
        &mut wb_ex,
        "cadio.open_share",
        &json!({ "token": js_example_token }),
    )
    .expect("open JS-generated example share token");
    assert!(!wb_ex.start);
    assert!(wb_ex.focus_parameters_open());
    assert!(
        wb_ex
            .session()
            .computed_features()
            .iter()
            .any(|f| f.body.is_some())
    );

    let js_rs_token = "v1.z.TY3bCoJAFEV_5bB7mQEbhtCICfuG3jsRY9qF8iijYSH-ezS-9LY2bNYa8YBD6JBA4NA-fV-ZODs4LA6tD75Wwcu1opxW1lhj8o01Vh9Zzo10PQ33sr85uqxTyim1xm5Z2ldBF6GoU5qWO9r70NPIQkSRnZNqUDwXGdoUzfukGEVTfhgJ1bWKYh3xF54p_QfNMrEgQQs3Iv7hsmyavg";
    let mut wb_rs = Workbench::at_start();
    handle_web_host_event(
        &mut wb_rs,
        "cadio.open_share",
        &json!({ "token": js_rs_token }),
    )
    .expect("open JS-generated Rust DSL share token");
    assert!(wb_rs.focus_parameters_open());
    let rs_body = wb_rs
        .session()
        .computed_features()
        .iter()
        .find_map(|f| f.body.as_ref())
        .expect("materialized JS-shared Rust plate");
    let expected_vol = 55.0 * 20.0 * 8.0;
    let actual_vol = cadio_kernel::mass::volume(rs_body);
    assert!(
        (actual_vol - expected_vol).abs() < 0.1,
        "JS-shared Rust plate with width=55 override: got {actual_vol}, expected {expected_vol}"
    );

    // 2. Full `Copy Share Link` -> `cadio.open_share` -> STEP/3MF/STL round-trip on live session.
    let (share_url, share_token) =
        crate::web::encode_session_share_url(wb_rs.session()).expect("encode session share url");
    assert!(share_url.starts_with("https://usecad.io/app/#share=v1."));
    let mut wb_reopened = Workbench::at_start();
    handle_web_host_event(
        &mut wb_reopened,
        "cadio.open_share",
        &json!({ "token": share_token }),
    )
    .expect("reopen copied share link");
    let reopened_body = wb_reopened
        .session()
        .computed_features()
        .iter()
        .find_map(|f| f.body.as_ref())
        .expect("reopened body");
    assert!((cadio_kernel::mass::volume(reopened_body) - expected_vol).abs() < 0.1);
    for fmt in [
        WebExportFormat::Step,
        WebExportFormat::ThreeMf,
        WebExportFormat::Stl,
    ] {
        let dl = export_session_download(wb_reopened.session(), fmt)
            .unwrap_or_else(|err| panic!("export {fmt:?} failed after share round-trip: {err}"));
        assert!(dl.byte_len > 0);
    }

    // 3. Honest refusals on malformed, unknown-version, oversized, and unsafe `#share=` tokens
    //    must preserve active tabs and undo history untouched.
    let tabs_before = wb_reopened.tabs().tabs.len();
    for bad_token in [
        "".to_owned(),
        "v9.r.e30".to_owned(),
        "v1.x.e30".to_owned(),
        "v1.r.!!!bad!!!".to_owned(),
        format!(
            "v1.r.{}",
            "A".repeat(crate::web::MAX_SHARE_TOKEN_BYTES + 16)
        ),
        format!(
            "v1.r.{}",
            crate::web::base64url_encode(
                br#"{"k":"rs","s":"pub fn p() -> Part { unsafe { Part::new(\"x\") } }"}"#
            )
        ),
    ] {
        let err = handle_web_host_event(
            &mut wb_reopened,
            "cadio.open_share",
            &json!({ "token": bad_token }),
        );
        assert!(
            err.is_err(),
            "corrupt/unsafe share token must refuse cleanly"
        );
        assert_eq!(wb_reopened.tabs().tabs.len(), tabs_before);
    }
}
