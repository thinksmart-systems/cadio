//! Month 2 robot joint assembly: configuration switching, undo/redo, lint negative control,
//! associative A3 drawings, computed BOM, and independent Open CASCADE STEP readback.
use super::{check_transfer, fs, json, run_plan};
use crate::support::TempDirGuard;
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::path::Path;

fn check_product(step: &Path, shaft_d: f64, bolt_circle_d: f64, flange_offset: f64) -> f64 {
    let r_s = shaft_d * 0.5;
    let r_b = bolt_circle_d * 0.5;
    let r_h = 2.6_f64;

    let motor = PI * r_b.powi(2) * 36.0;
    let shaft = PI * r_s.powi(2) * 42.0;
    let bracket = ((bolt_circle_d + 36.0) * (bolt_circle_d + 24.0)
        - PI * (r_s + 2.0).powi(2)
        - 4.0 * PI * r_h.powi(2))
        * 8.0;
    let reducer = PI * ((r_b + 10.0).powi(2) - (r_s + 1.0).powi(2) - 4.0 * r_h.powi(2)) * 22.0;
    let flange = PI * ((r_b + 5.0).powi(2) - (r_s + 0.1).powi(2) - 4.0 * r_h.powi(2)) * 10.0;
    let cover_outer = PI * (r_b + 10.0).powi(2) * 22.0;
    let cover_cavity = PI * (r_b + 6.0).powi(2) * 18.0;
    let cover = cover_outer - cover_cavity;
    let shank = PI * 2.5_f64.powi(2) * 34.0;
    let head = PI * 4.0_f64.powi(2) * 5.0;
    let screw = shank + head;
    let total = motor + shaft + bracket + reducer + flange + cover + 4.0 * screw;

    // Independent analytical first moments about the world origin.
    let cover_z = (cover_outer * 33.0 - cover_cavity * 31.0) / cover;
    let screw_z = (32.0 + flange_offset) + (head * 2.5 - shank * 17.0) / screw;
    let centers = [
        [0.0, 0.0, -26.0],
        [0.0, 0.0, 13.0],
        [0.0, 0.0, -4.0],
        [0.0, 0.0, 11.0],
        [0.0, 0.0, 27.0 + flange_offset],
        [0.0, 0.0, cover_z],
        [r_b, 0.0, screw_z],
        [-r_b, 0.0, screw_z],
        [0.0, r_b, screw_z],
        [0.0, -r_b, screw_z],
    ];

    let mut args = vec!["58".to_owned(), total.to_string()];
    args.extend(centers.into_iter().flatten().map(|v| v.to_string()));
    check_transfer(step, &args.iter().map(String::as_str).collect::<Vec<_>>());
    total
}

#[test]
fn robot_joint_configurations_preserve_fits_drawings_bom_undo_and_step_readback() {
    let tmp = TempDirGuard::new("robot-joint");
    let source = tmp.path("source.cadio");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/verified-edits/robot_joint.cadio"),
        &source,
    )
    .unwrap();

    // Direct parameter edit from Standard -> HeavyDuty, plus single-step undo & redo.
    let step_std_direct = tmp.path("std-direct.step");
    let step_hd_direct = tmp.path("hd-direct.step");
    let step_after_undo = tmp.path("after-undo.step");
    let step_after_redo = tmp.path("after-redo.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":source}},
            {"id":"doc.export_step","params":{"path":step_std_direct}},
            {"id":"doc.set_parameter","params":{"name":"shaft_d","expr":"16"}},
            {"id":"doc.set_parameter","params":{"name":"bolt_circle_d","expr":"52"}},
            {"id":"doc.export_step","params":{"path":step_hd_direct}},
            {"id":"doc.undo","params":{}},
            {"id":"doc.undo","params":{}},
            {"id":"doc.export_step","params":{"path":step_after_undo}},
            {"id":"doc.redo","params":{}},
            {"id":"doc.redo","params":{}},
            {"id":"doc.export_step","params":{"path":step_after_redo}}
        ]),
    );
    assert!(
        fs::read(&step_std_direct).unwrap() == fs::read(&step_after_undo).unwrap(),
        "undoing shaft_d and bolt_circle_d edits must restore byte-identical Standard STEP"
    );
    assert!(
        fs::read(&step_hd_direct).unwrap() == fs::read(&step_after_redo).unwrap(),
        "redoing shaft_d and bolt_circle_d edits must restore byte-identical HeavyDuty STEP"
    );

    // Single-step configuration switch undo/redo from Standard -> HeavyDuty -> Standard -> HeavyDuty.
    let step_cfg_undo = tmp.path("cfg-undo.step");
    let step_cfg_redo = tmp.path("cfg-redo.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":source}},
            {"id":"doc.activate_configuration","params":{"name":"HeavyDuty"}},
            {"id":"doc.undo","params":{}},
            {"id":"doc.export_step","params":{"path":step_cfg_undo}},
            {"id":"doc.redo","params":{}},
            {"id":"doc.export_step","params":{"path":step_cfg_redo}}
        ]),
    );
    assert!(
        fs::read(&step_std_direct).unwrap() == fs::read(&step_cfg_undo).unwrap(),
        "single-step undo of configuration activation must restore byte-identical Standard STEP"
    );
    assert!(
        fs::read(&step_hd_direct).unwrap() == fs::read(&step_cfg_redo).unwrap(),
        "single-step redo of configuration activation must restore byte-identical HeavyDuty STEP"
    );

    for (variant, shaft_d, bolt_circle_d, flange_offset, expect_interference) in [
        ("Standard", 12.0, 44.0, 0.0, false),
        ("HeavyDuty", 16.0, 52.0, 0.0, false),
        ("Misaligned", 16.0, 52.0, -6.0, true),
    ] {
        let saved = tmp.path(&format!("{variant}.cadio"));
        let first = tmp.path(&format!("{variant}.step"));
        let reopened = tmp.path(&format!("{variant}-reopened.step"));
        let drawing = tmp.path(&format!("{variant}.svg"));

        run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.open","params":{"path":source}},
                {"id":"doc.activate_configuration","params":{"name":variant}},
                {"id":"doc.save","params":{"path":saved}},
                {"id":"doc.export_step","params":{"path":first}}
            ]),
        );

        let saved_text = fs::read_to_string(&saved).unwrap();
        assert!(
            saved_text.contains("! material f38 clear_acrylic\n"),
            "{variant}: transparent clear_acrylic inspection cover preset must survive save"
        );

        let out = run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.open","params":{"path":saved}},
                {"id":"doc.export_step","params":{"path":reopened}},
                {"id":"doc.export_drawing_sheet","params":{"sheet":"Joint","path":drawing}},
                {"id":"observe.bom","params":{}},
                {"id":"observe.lint","params":{"include_contacts":true}}
            ]),
        );

        assert!(
            fs::read(&first).unwrap() == fs::read(&reopened).unwrap(),
            "{variant} STEP changed after save/reopen"
        );
        if variant == "HeavyDuty" {
            assert!(
                fs::read(&step_hd_direct).unwrap() == fs::read(&reopened).unwrap(),
                "direct parameter edits must match HeavyDuty configuration byte-for-byte"
            );
        }

        let total = check_product(&reopened, shaft_d, bolt_circle_d, flange_offset);

        // Verify associative A3 drawing labels update with shaft_d and bolt_circle_d.
        let svg = fs::read_to_string(&drawing).unwrap();
        let bracket_w = bolt_circle_d + 36.0;
        let reducer_od = bolt_circle_d + 20.0;
        for label in [
            format!("{bracket_w:.2}"),
            format!("Ø{shaft_d:.2}"),
            format!("Ø{bolt_circle_d:.2}"),
            format!("Ø{reducer_od:.2}"),
            "Ø5.20".to_owned(),
        ] {
            assert!(
                svg.contains(&format!(">{label}</text>")),
                "{variant} drawing missing associative label {label}"
            );
        }

        // Verify computed BOM quantities (6 unique parts + 4 fasteners) and exact aggregate volume.
        let bom = out["steps"][3]["result"].as_array().unwrap();
        let mut quantities: Vec<_> = bom
            .iter()
            .map(|row| row["quantity"].as_u64().unwrap())
            .collect();
        quantities.sort_unstable();
        assert_eq!(
            quantities,
            [1, 1, 1, 1, 1, 1, 4],
            "{variant} BOM quantities"
        );
        let volume: f64 = bom.iter().map(|row| row["volume"].as_f64().unwrap()).sum();
        assert!(
            (volume - total).abs() < 1e-6,
            "{variant}: BOM volume {volume} vs analytical {total}"
        );

        // Verify observe.lint: clean on Standard & HeavyDuty, exact interference on Misaligned.
        let lint = &out["steps"][4]["result"];
        assert_eq!(
            lint["contacts"].as_array().unwrap().len(),
            45,
            "{variant} expected 45 pairwise contact entries"
        );
        assert_eq!(
            lint["clean"], !expect_interference,
            "{variant}: unexpected lint findings: {}",
            lint["findings"]
        );
        if expect_interference {
            let findings = lint["findings"].as_array().unwrap();
            assert_eq!(findings.len(), 1, "{variant}: expected single interference");
            assert_eq!(findings[0]["code"], "intersecting");
            assert_eq!(findings[0]["bodies"], json!(["f36", "f37"]));
            let r_s = shaft_d * 0.5;
            let r_b = bolt_circle_d * 0.5;
            let expected_overlap =
                PI * ((r_b + 5.0).powi(2) - (r_s + 1.0).powi(2) - 4.0 * 2.6_f64.powi(2)) * 6.0;
            let actual = findings[0]["value"].as_f64().unwrap();
            assert!(
                (actual - expected_overlap).abs() < 1e-6,
                "{variant}: overlap {actual} vs analytical {expected_overlap}"
            );
        }
    }
}

fn select_cam_faces(
    faces: &[serde_json::Value],
    body_id: &str,
) -> (u64, f64, f64, Vec<u64>, u64, f64) {
    let top_face = faces
        .iter()
        .filter(|f| f["surface"] == "plane" && f["normal"][2].as_f64().unwrap() > 0.99)
        .max_by(|a, b| {
            a["bbox"][1][2]
                .as_f64()
                .unwrap()
                .total_cmp(&b["bbox"][1][2].as_f64().unwrap())
        })
        .unwrap_or_else(|| panic!("{body_id}: missing +Z top planar face"));
    let top_face_id = top_face["face_id"].as_u64().unwrap();
    let z_top = top_face["bbox"][1][2].as_f64().unwrap();
    let z_bot = faces
        .iter()
        .map(|f| f["bbox"][0][2].as_f64().unwrap())
        .fold(f64::INFINITY, f64::min);
    let mut bolt_holes: Vec<u64> = faces
        .iter()
        .filter(|f| {
            if f["surface"] != "cylinder" {
                return false;
            }
            let dx = f["bbox"][1][0].as_f64().unwrap() - f["bbox"][0][0].as_f64().unwrap();
            let dy = f["bbox"][1][1].as_f64().unwrap() - f["bbox"][0][1].as_f64().unwrap();
            (4.8..=5.6).contains(&dx) && (4.8..=5.6).contains(&dy)
        })
        .map(|f| f["face_id"].as_u64().unwrap())
        .collect();
    bolt_holes.sort_unstable();
    assert_eq!(
        bolt_holes.len(),
        4,
        "{body_id}: expected 4 M5 bolt-hole faces, found {bolt_holes:?}"
    );
    let central_bore = faces
        .iter()
        .filter(|f| {
            if f["surface"] != "cylinder" {
                return false;
            }
            let cx = 0.5 * (f["bbox"][0][0].as_f64().unwrap() + f["bbox"][1][0].as_f64().unwrap());
            let cy = 0.5 * (f["bbox"][0][1].as_f64().unwrap() + f["bbox"][1][1].as_f64().unwrap());
            cx.abs() < 1e-3 && cy.abs() < 1e-3
        })
        .min_by(|a, b| {
            let da = a["bbox"][1][0].as_f64().unwrap() - a["bbox"][0][0].as_f64().unwrap();
            let db = b["bbox"][1][0].as_f64().unwrap() - b["bbox"][0][0].as_f64().unwrap();
            da.total_cmp(&db)
        })
        .unwrap_or_else(|| panic!("{body_id}: missing coaxial central bore face"));
    let central_bore_face_id = central_bore["face_id"].as_u64().unwrap();
    let central_bore_d =
        central_bore["bbox"][1][0].as_f64().unwrap() - central_bore["bbox"][0][0].as_f64().unwrap();
    assert!(
        (8.0..=30.0).contains(&central_bore_d),
        "{body_id}: unexpected central bore diameter {central_bore_d}"
    );
    (
        top_face_id,
        z_top,
        z_bot,
        bolt_holes,
        central_bore_face_id,
        central_bore_d,
    )
}

#[test]
fn robot_joint_manufacturing_pack_covers_mass_meshes_cnc_gcode_and_a3_drawings() {
    let tmp = TempDirGuard::new("robot-joint-mfg");
    let source = tmp.path("source.cadio");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/verified-edits/robot_joint.cadio"),
        &source,
    )
    .unwrap();

    // Engineering material densities (g/cm³): 6061-T6 Al = 2.70, 4140/304 Steel = 7.85,
    // Cast Acrylic = 1.19.
    let densities: BTreeMap<&str, f64> = BTreeMap::from([
        ("f1", 2.70),  // Motor body (anodized_black reference envelope)
        ("f2", 7.85),  // Output shaft (4140 chrome steel)
        ("f8", 2.70),  // Mounting bracket (6061-T6 Al)
        ("f17", 2.70), // Reducer housing (6061-T6 Al)
        ("f26", 2.70), // Output flange (6061-T6 Al)
        ("f29", 1.19), // Inspection cover (Cast Acrylic)
        ("f32", 7.85), // 4x M5x34 socket cap screws (304/alloy steel)
    ]);

    let mut assembly_mass_by_variant: BTreeMap<&str, f64> = BTreeMap::new();

    for (variant, shaft_d, bolt_circle_d, expect_interference) in [
        ("Standard", 12.0_f64, 44.0_f64, false),
        ("HeavyDuty", 16.0_f64, 52.0_f64, false),
        ("Misaligned", 16.0_f64, 52.0_f64, true),
    ] {
        let asm_3mf = tmp.path(&format!("{variant}.3mf"));
        let bracket_stl = tmp.path(&format!("{variant}_f35.stl"));
        let drawing_svg = tmp.path(&format!("{variant}_Joint.svg"));
        let drawing_pdf = tmp.path(&format!("{variant}_Joint.pdf"));

        let mut steps = vec![
            json!({"id":"doc.open","params":{"path":source}}),
            json!({"id":"doc.activate_configuration","params":{"name":variant}}),
            json!({"id":"observe.bom","params":{}}),
            json!({"id":"observe.lint","params":{"include_contacts":true}}),
            json!({"id":"doc.export_3mf","params":{"path":asm_3mf}}),
            json!({"id":"doc.export_stl","params":{"id":"f35","path":bracket_stl,"binary":true}}),
            json!({"id":"doc.export_drawing_sheet","params":{"sheet":"Joint","path":drawing_svg}}),
            json!({"id":"doc.export_drawing_sheet","params":{"sheet":"Joint","path":drawing_pdf}}),
        ];
        if !expect_interference {
            steps.extend([
                json!({"id":"observe.lint","params":{
                    "min_wall":1.0,
                    "max_overhang_deg":45.0,
                    "build_axis":"-z"
                }}),
                json!({"id":"observe.lint","params":{
                    "min_wall":1.0,
                    "min_internal_fillet":0.5,
                    "max_pocket_aspect_ratio":6.0,
                    "check_undercuts":true,
                    "tool_axes":["z","-z"]
                }}),
                json!({"id":"observe.topology","params":{"body_id":"f35","kind":"faces","limit":64}}),
                json!({"id":"observe.topology","params":{"body_id":"f36","kind":"faces","limit":64}}),
                json!({"id":"observe.topology","params":{"body_id":"f37","kind":"faces","limit":64}}),
            ]);
        }
        let out = run_plan(&tmp.path(""), serde_json::Value::Array(steps));

        // 1. BOM volumes & material-assigned mass budget against closed-form analytical volumes.
        let r_s = shaft_d * 0.5;
        let r_b = bolt_circle_d * 0.5;
        let r_h = 2.6_f64;
        let expected_vols: BTreeMap<&str, f64> = BTreeMap::from([
            ("f1", PI * r_b.powi(2) * 36.0),
            ("f2", PI * r_s.powi(2) * 42.0),
            (
                "f8",
                ((bolt_circle_d + 36.0) * (bolt_circle_d + 24.0)
                    - PI * (r_s + 2.0).powi(2)
                    - 4.0 * PI * r_h.powi(2))
                    * 8.0,
            ),
            (
                "f17",
                PI * ((r_b + 10.0).powi(2) - (r_s + 1.0).powi(2) - 4.0 * r_h.powi(2)) * 22.0,
            ),
            (
                "f26",
                PI * ((r_b + 5.0).powi(2) - (r_s + 0.1).powi(2) - 4.0 * r_h.powi(2)) * 10.0,
            ),
            (
                "f29",
                PI * (r_b + 10.0).powi(2) * 22.0 - PI * (r_b + 6.0).powi(2) * 18.0,
            ),
            (
                "f32",
                4.0 * (PI * 2.5_f64.powi(2) * 34.0 + PI * 4.0_f64.powi(2) * 5.0),
            ),
        ]);
        let bom = out["steps"][2]["result"].as_array().unwrap();
        assert_eq!(bom.len(), 7, "{variant}: expected 7 BOM definitions");
        let mut total_mass_g = 0.0;
        let mut expected_mass_g = 0.0;
        for row in bom {
            let def = row["definition"].as_str().unwrap();
            let vol = row["volume"].as_f64().unwrap();
            let expected_vol = expected_vols[def];
            assert!(
                (vol - expected_vol).abs() < 1e-6,
                "{variant}/{def}: BOM volume {vol} vs analytical {expected_vol}"
            );
            let density = densities[def];
            total_mass_g += (vol / 1000.0) * density;
            expected_mass_g += (expected_vol / 1000.0) * density;
        }
        assert!(
            (total_mass_g - expected_mass_g).abs() < 1e-6,
            "{variant}: mass {total_mass_g} g vs analytical {expected_mass_g} g"
        );
        assembly_mass_by_variant.insert(variant, total_mass_g);

        // 2. Clean observe.lint on Standard/HeavyDuty and expected interference on Misaligned.
        let lint = &out["steps"][3]["result"];
        assert_eq!(lint["clean"], !expect_interference, "{variant}: {lint}");
        if expect_interference {
            let findings = lint["findings"].as_array().unwrap();
            assert_eq!(findings.len(), 1);
            assert_eq!(findings[0]["code"], "intersecting");
            assert_eq!(findings[0]["bodies"], json!(["f36", "f37"]));
        }

        // 3. Watertight 3MF assembly & binary STL export verification via cadio-exchange readers.
        let three_mf = cadio_exchange::read_3mf(&asm_3mf).unwrap();
        assert_eq!(
            three_mf.objects.len(),
            7,
            "{variant}: 3MF unique mesh objects"
        );
        assert_eq!(three_mf.items.len(), 10, "{variant}: 3MF build instances");
        for obj in &three_mf.objects {
            assert!(
                !obj.triangles.is_empty() && cadio_kernel::is_closed(&obj.triangles),
                "{variant}: 3MF object `{}` must be watertight",
                obj.name
            );
            let mesh_vol = cadio_kernel::mesh_volume(&obj.triangles);
            assert!(
                mesh_vol.is_finite() && mesh_vol > 0.0,
                "{variant}: 3MF object `{}` must enclose positive volume",
                obj.name
            );
        }
        let (stl_tris, _header) = cadio_exchange::stl::read_binary(&bracket_stl).unwrap();
        assert!(
            !stl_tris.is_empty() && cadio_kernel::is_closed(&stl_tris),
            "{variant}: f35 binary STL must be watertight"
        );
        let stl_vol = cadio_kernel::mesh_volume(&stl_tris);
        assert!(
            (stl_vol - expected_vols["f8"]).abs() / expected_vols["f8"] < 1e-3,
            "{variant}: f35 STL volume {stl_vol} diverges from B-Rep {}",
            expected_vols["f8"]
        );

        // 4. A3 SVG + PDF associative drawing sheets.
        let svg_meta = &out["steps"][6]["result"];
        let pdf_meta = &out["steps"][7]["result"];
        assert_eq!(svg_meta["size_mm"], json!([420.0, 297.0]));
        assert_eq!(pdf_meta["size_mm"], json!([420.0, 297.0]));
        assert_eq!(svg_meta["views"], json!(["front", "top"]));
        assert_eq!(pdf_meta["views"], json!(["front", "top"]));
        assert_eq!(svg_meta["annotations"], 5);
        assert_eq!(pdf_meta["annotations"], 5);
        let svg_text = fs::read_to_string(&drawing_svg).unwrap();
        assert!(svg_text.contains(&format!(">Ø{shaft_d:.2}</text>")));
        assert!(svg_text.contains(&format!(">Ø{bolt_circle_d:.2}</text>")));
        let pdf_bytes = fs::read(&drawing_pdf).unwrap();
        assert!(
            pdf_bytes.starts_with(b"%PDF-") && pdf_bytes.len() > 1000,
            "{variant}: A3 PDF drawing must be non-empty and carry %PDF- header"
        );

        if expect_interference {
            continue;
        }

        // 5. CNC DFM + inverted-Z print DFM + B-Rep gouge-verified 3-axis G-code for machined
        //    aluminum parts (f35 mounting bracket, f36 reducer housing, f37 output flange).
        assert_eq!(
            out["steps"][8]["result"]["clean"], true,
            "{variant}: inverted -Z printability DFM should be clean"
        );
        let cnc_findings = out["steps"][9]["result"]["findings"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        for forbidden_code in [
            "thin_wall",
            "internal_fillet_violation",
            "pocket_aspect_violation",
            "dfm_check_unsupported",
        ] {
            assert!(
                !cnc_findings.iter().any(|f| f["code"] == forbidden_code),
                "{variant}: unexpected CNC DFM finding `{forbidden_code}`: {cnc_findings:?}"
            );
        }

        let flat_tool = json!({
            "tool_number": 1,
            "kind": "flat_end_mill",
            "diameter_mm": 6.0,
            "flute_length_mm": 30.0,
            "corner_radius_mm": 0.0,
            "spindle_rpm": 10000.0,
            "feed_mm_min": 800.0,
            "plunge_mm_min": 250.0
        });
        let drill_tool = json!({
            "tool_number": 2,
            "kind": "drill",
            "diameter_mm": 5.2,
            "flute_length_mm": 35.0,
            "corner_radius_mm": 0.0,
            "spindle_rpm": 4200.0,
            "feed_mm_min": 220.0,
            "plunge_mm_min": 220.0
        });

        // Batch all 3 machined aluminum parts (f35, f36, f37) in one session to avoid
        // reopening the assembly per part, including central-bore pilot/finish/H7-ream machining
        // (regression check for Codex P1 so no solid stock remains in the central shaft bore).
        let mut cam_steps = vec![
            json!({"id":"doc.open","params":{"path":source}}),
            json!({"id":"doc.activate_configuration","params":{"name":variant}}),
        ];
        let mut expected_exports: Vec<(&str, u16, bool, f64, std::path::PathBuf, usize)> =
            Vec::new();
        let mut next_tp_num = 64u32;
        for (topo_step_idx, part_id, prog_no) in
            [(10usize, "f35", 35u16), (11, "f36", 36), (12, "f37", 37)]
        {
            let faces = out["steps"][topo_step_idx]["result"]["faces"]
                .as_array()
                .unwrap();
            let (top_face_id, z_top, z_bot, bolt_holes, bore_face_id, bore_d) =
                select_cam_faces(faces, part_id);
            let depth_mm = z_top - z_bot;
            let is_h7 = part_id == "f37";
            let nc_path = tmp.path(&format!("{variant}_{part_id}.nc"));
            let op_count = if is_h7 { 6u32 } else { 5u32 };
            let tp_ids: Vec<String> = (0..op_count)
                .map(|offset| format!("f{}", next_tp_num + offset))
                .collect();
            next_tp_num += op_count;
            let pilot_tool = json!({
                "tool_number": 3,
                "kind": "drill",
                "diameter_mm": (bore_d * 50.0).round() / 100.0,
                "flute_length_mm": 40.0,
                "corner_radius_mm": 0.0,
                "spindle_rpm": 3200.0,
                "feed_mm_min": 200.0,
                "plunge_mm_min": 200.0
            });
            cam_steps.extend([
                json!({"id":"doc.generate_toolpath","params":{
                    "body_id": part_id,
                    "name": format!("{part_id} Facing"),
                    "tool": flat_tool,
                    "safe_z_mm": 10.0,
                    "operation": {
                        "kind": "facing",
                        "stock_z_top_mm": z_top + 1.0,
                        "target_z_mm": z_top,
                        "stepover_mm": 3.5,
                        "axial_depth_mm": 1.0
                    }
                }}),
                json!({"id":"doc.generate_toolpath","params":{
                    "body_id": part_id,
                    "name": format!("{part_id} Outer Contour"),
                    "tool": flat_tool,
                    "safe_z_mm": 10.0,
                    "operation": {
                        "kind": "contour_25d",
                        "profile_face_id": top_face_id,
                        "depth_mm": depth_mm,
                        "axial_depth_mm": 4.0,
                        "climb": true
                    }
                }}),
                json!({"id":"doc.generate_toolpath","params":{
                    "body_id": part_id,
                    "name": format!("{part_id} 4x M5 Bolt Holes"),
                    "tool": drill_tool,
                    "safe_z_mm": 10.0,
                    "operation": {
                        "kind": "drill_cycle",
                        "hole_face_ids": bolt_holes,
                        "peck_depth_mm": 4.0,
                        "retract_z_mm": z_top + 5.0
                    }
                }}),
                json!({"id":"doc.generate_toolpath","params":{
                    "body_id": part_id,
                    "name": format!("{part_id} Central Bore Pilot"),
                    "tool": pilot_tool,
                    "safe_z_mm": 10.0,
                    "operation": {
                        "kind": "drill_cycle",
                        "hole_face_ids": [bore_face_id],
                        "peck_depth_mm": 4.0,
                        "retract_z_mm": z_top + 5.0
                    }
                }}),
            ]);
            if is_h7 {
                let preream_tool = json!({
                    "tool_number": 4,
                    "kind": "drill",
                    "diameter_mm": ((bore_d - 0.4) * 100.0).round() / 100.0,
                    "flute_length_mm": 40.0,
                    "corner_radius_mm": 0.0,
                    "spindle_rpm": 2200.0,
                    "feed_mm_min": 160.0,
                    "plunge_mm_min": 160.0
                });
                let reamer_tool = json!({
                    "tool_number": 5,
                    "kind": "drill",
                    "diameter_mm": (bore_d * 100.0).round() / 100.0,
                    "flute_length_mm": 40.0,
                    "corner_radius_mm": 0.0,
                    "spindle_rpm": 1200.0,
                    "feed_mm_min": 80.0,
                    "plunge_mm_min": 80.0
                });
                cam_steps.extend([
                    json!({"id":"doc.generate_toolpath","params":{
                        "body_id": part_id,
                        "name": format!("{part_id} Central Bore Pre-Ream"),
                        "tool": preream_tool,
                        "safe_z_mm": 10.0,
                        "operation": {
                            "kind": "drill_cycle",
                            "hole_face_ids": [bore_face_id],
                            "peck_depth_mm": 4.0,
                            "retract_z_mm": z_top + 5.0
                        }
                    }}),
                    json!({"id":"doc.generate_toolpath","params":{
                        "body_id": part_id,
                        "name": format!("{part_id} Central Bore H7 Finish Ream"),
                        "tool": reamer_tool,
                        "safe_z_mm": 10.0,
                        "operation": {
                            "kind": "drill_cycle",
                            "hole_face_ids": [bore_face_id],
                            "retract_z_mm": z_top + 5.0
                        }
                    }}),
                ]);
            } else {
                let bore_drill_tool = json!({
                    "tool_number": 4,
                    "kind": "drill",
                    "diameter_mm": (bore_d * 100.0).round() / 100.0,
                    "flute_length_mm": 40.0,
                    "corner_radius_mm": 0.0,
                    "spindle_rpm": 1800.0,
                    "feed_mm_min": 140.0,
                    "plunge_mm_min": 140.0
                });
                cam_steps.push(json!({"id":"doc.generate_toolpath","params":{
                    "body_id": part_id,
                    "name": format!("{part_id} Central Bore Finish Drill"),
                    "tool": bore_drill_tool,
                    "safe_z_mm": 10.0,
                    "operation": {
                        "kind": "drill_cycle",
                        "hole_face_ids": [bore_face_id],
                        "peck_depth_mm": 4.0,
                        "retract_z_mm": z_top + 5.0
                    }
                }}));
            }
            let export_step_idx = cam_steps.len();
            cam_steps.push(json!({"id":"doc.export_gcode","params":{
                "toolpath_ids": tp_ids,
                "program_number": prog_no,
                "unit": "mm",
                "path": nc_path
            }}));
            expected_exports.push((part_id, prog_no, is_h7, z_bot, nc_path, export_step_idx));
        }
        let verify_step_idx = cam_steps.len();
        cam_steps.push(json!({"id":"observe.cam_verify","params":{}}));

        let cam = run_plan(&tmp.path(""), serde_json::Value::Array(cam_steps));
        let verify = &cam["steps"][verify_step_idx]["result"];
        assert_eq!(verify["verified_count"], 16);
        assert_eq!(verify["all_passed"], true, "{variant}: {verify}");
        for entry in verify["entries"].as_array().unwrap() {
            assert_eq!(entry["gouge_count"], 0, "{variant}: {entry}");
        }
        for (part_id, prog_no, is_h7, z_bot, nc_path, export_step_idx) in expected_exports {
            let gcode_meta = &cam["steps"][export_step_idx]["result"];
            assert!(
                gcode_meta["line_count"].as_u64().unwrap() >= 60,
                "{variant}/{part_id}: expected non-empty multi-op G-code program"
            );
            let nc_text = fs::read_to_string(&nc_path).unwrap();
            assert!(
                nc_text.is_ascii(),
                "{variant}/{part_id}: G-code must be ASCII"
            );
            assert!(nc_text.contains(&format!("O{prog_no:04}")));
            assert!(nc_text.contains("G21"));
            assert!(nc_text.contains("G83"));
            assert!(nc_text.contains("M30"));
            // Verify raw Cadio kernel CAM emits central shaft bore cycles at X0.000 Y0.000 down to
            // the bore exit plane `z_bot` (full-diameter drill-tip / H7 reamer breakthrough
            // overtravel into under-part fixture clearance is added and verified by
            // `scripts/robot_joint_mfg_pack.py::apply_through_hole_breakthrough`).
            let bore_cycle_depth = |prefix: &str| -> Option<f64> {
                nc_text.lines().find_map(|line| {
                    let rest = line.trim().strip_prefix(prefix)?;
                    let z_tok = rest
                        .split_whitespace()
                        .find_map(|tok| tok.strip_prefix('Z'))?;
                    z_tok.parse::<f64>().ok()
                })
            };
            let peck_z = bore_cycle_depth("G98 G83 X0.000 Y0.000 ").unwrap_or_else(|| {
                panic!("{variant}/{part_id}: G-code missing central bore G83 cycle at X0 Y0:\n{nc_text}")
            });
            assert!(
                peck_z <= z_bot + 1e-3,
                "{variant}/{part_id}: central bore G83 Z={peck_z:.3} must reach at least z_bot={z_bot:.3}"
            );
            assert!(
                nc_text.contains("T3 M06") && nc_text.contains("T4 M06"),
                "{variant}/{part_id}: expected central-bore pilot (T3) and finish/pre-ream (T4) tool changes"
            );
            if is_h7 {
                let ream_z = bore_cycle_depth("G98 G81 X0.000 Y0.000 ").unwrap_or_else(|| {
                    panic!("{variant}/{part_id}: output flange G-code missing H7 G81 finish ream at X0 Y0:\n{nc_text}")
                });
                assert!(
                    nc_text.contains("T5 M06") && ream_z <= z_bot + 1e-3,
                    "{variant}/{part_id}: output flange H7 G81 ream Z={ream_z:.3} must reach at least z_bot={z_bot:.3}"
                );
            }
        }
    }

    assert!(
        assembly_mass_by_variant["HeavyDuty"] > assembly_mass_by_variant["Standard"] + 150.0,
        "HeavyDuty mass ({:.2} g) must significantly exceed Standard ({:.2} g)",
        assembly_mass_by_variant["HeavyDuty"],
        assembly_mass_by_variant["Standard"]
    );
}
