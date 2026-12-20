//! The aggregate volume cannot distinguish a collision, a floating cover and a seat.
use super::{check_transfer, fs, json, run_plan};
use crate::support::TempDirGuard;
use std::f64::consts::PI;
use std::path::Path;

fn check_product(step: &Path, height: f64, cover_z: f64) -> f64 {
    let blank = 100. * 65. * height;
    let cavity = 95. * 60. * (height - 2.5);
    let opening = 13. * 6. * 2.5;
    let shell = blank - cavity - opening;
    let board = (90. * 55. - 4. * PI * 1.6_f64.powi(2)) * 1.6;
    let cover = (100. * 65. - (4. - PI) * 4_f64.powi(2)) * 3.;
    let post = (8. * 8. - PI * 1.6_f64.powi(2)) * 6.;
    let shank = PI * 1.5_f64.powi(2) * 7.;
    let head = PI * 2.75_f64.powi(2) * 2.;
    let total = shell + board + cover + 12. * 9. * 5. + 4. * (post + shank + head);

    // Compute first moments about the fixed datums, independently of the document.
    let mid = height * 0.5 - 15.;
    let shell_z = (blank * mid - cavity * (mid + 1.25) + opening * 2.4) / shell;
    let screw_z = -4.9 + (head - shank * 3.5) / (head + shank);
    let mut centers = vec![
        [0., opening * 31.25 / shell, shell_z],
        [0., 0., -5.7],
        [0., 0., cover_z],
        [0., -29., -2.4],
    ];
    for x in [-40., 40.] {
        for y in [-22.5, 22.5] {
            centers.push([x, y, -9.5]);
            centers.push([x, y, screw_z]);
        }
    }
    let mut args = vec!["89".to_owned(), total.to_string()];
    args.extend(centers.into_iter().flatten().map(|v| v.to_string()));
    check_transfer(step, &args.iter().map(String::as_str).collect::<Vec<_>>());
    total
}

#[test]
fn raising_the_pcb_enclosure_preserves_its_board_and_requires_the_cover_to_seat() {
    let tmp = TempDirGuard::new("pcb-enclosure");
    let source = tmp.path("source.cadio");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/verified-edits/pcb_enclosure.cadio"),
        &source,
    )
    .unwrap();
    let raised = tmp.path("raised.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":source}},
            {"id":"doc.set_parameter","params":{"name":"H","expr":"38"}},
            {"id":"doc.export_step","params":{"path":raised}}
        ]),
    );
    for (variant, height, z, issue) in [
        ("Standard", 30., 16.5, None),
        ("OldCover", 38., 16.5, Some("intersecting")),
        ("Floating", 38., 26.5, Some("fit_mismatch")),
        ("Seated", 38., 24.5, None),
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
        let out = run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.open","params":{"path":saved}},
                {"id":"doc.export_step","params":{"path":reopened}},
                {"id":"doc.export_drawing_sheet","params":{"sheet":"PCB","path":drawing}},
                {"id":"observe.bom","params":{}},
                {"id":"observe.lint","params":{"include_contacts":true}}
            ]),
        );
        assert!(
            fs::read(first).unwrap() == fs::read(&reopened).unwrap(),
            "{variant} changed after reopen"
        );
        if variant == "Seated" {
            assert!(
                fs::read(&raised).unwrap() == fs::read(&reopened).unwrap(),
                "changing H directly must move the cover with its seat"
            );
        }
        let total = check_product(&reopened, height, z);
        let svg = fs::read_to_string(drawing).unwrap();
        for label in [&format!("{height:.2}"), "13.00", "6.00", "Ø3.20"] {
            assert!(
                svg.contains(&format!(">{label}</text>")),
                "{variant} lost {label}"
            );
        }
        let bom = out["steps"][3]["result"].as_array().unwrap();
        let mut quantities: Vec<_> = bom
            .iter()
            .map(|row| row["quantity"].as_u64().unwrap())
            .collect();
        quantities.sort_unstable();
        assert_eq!(quantities, [1, 1, 1, 1, 4, 4]);
        let volume: f64 = bom.iter().map(|row| row["volume"].as_f64().unwrap()).sum();
        assert!(
            (volume - total).abs() < 1e-6,
            "{variant}: {volume} vs {total}"
        );
        let lint = &out["steps"][4]["result"];
        assert_eq!(lint["contacts"].as_array().unwrap().len(), 66);
        assert_eq!(
            lint["clean"],
            issue.is_none(),
            "{variant}: {}",
            lint["findings"]
        );
        if let Some(code) = issue {
            let findings = lint["findings"].as_array().unwrap();
            assert_eq!(findings.len(), 1);
            assert_eq!(findings[0]["code"], code);
            assert_eq!(findings[0]["bodies"], json!(["f24", "f26"]));
            // The old lid intersects the full wall perimeter over its 3 mm thickness.
            let expected = match code {
                "fit_mismatch" => 2.,
                "intersecting" => (100. * 65. - (4. - PI) * 4_f64.powi(2) - 95. * 60.) * 3.,
                _ => unreachable!(),
            };
            assert!((findings[0]["value"].as_f64().unwrap() - expected).abs() < 1e-6);
        }
    }
}
