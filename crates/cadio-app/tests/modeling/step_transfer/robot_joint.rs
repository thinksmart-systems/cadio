//! Month 2 robot joint assembly: configuration switching, undo/redo, lint negative control,
//! associative A3 drawings, computed BOM, and independent Open CASCADE STEP readback.
use super::{check_transfer, fs, json, run_plan};
use crate::support::TempDirGuard;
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
