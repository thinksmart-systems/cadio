// Project-specific acceptance tests. Evaluate the emitted plate through the CADIO CLI.
use serde_json::Value;
use std::process::Command;
fn verify(pilot: u32) {
    let build = Command::new(env!("CARGO_BIN_EXE_design"))
        .args(["emit", &pilot.to_string()])
        .output()
        .unwrap();
    assert!(build.status.success());
    let file = format!("pilot-{pilot}.cadio");
    std::fs::write(&file, &build.stdout).unwrap();
    let run = Command::new("cadio").args(["run", &file]).output().unwrap();
    assert!(run.status.success(), "cadio run failed");
    let report: Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(report["ok"], true);
    let doc = &report["document"];
    assert_eq!(doc["source"], "kernel");
    assert_eq!(doc["unit"], "mm");
    let volume = doc["features"][0]["volume"].as_f64().unwrap();
    // Cross-check the declared radius against the solid volume of this one-hole blank.
    let program = String::from_utf8(build.stdout).unwrap();
    let cut = program
        .lines()
        .find(|l| l.contains(" doc.cut_hole "))
        .unwrap();
    let json = cut
        .split_once(" doc.cut_hole ")
        .unwrap()
        .1
        .split(" ->")
        .next()
        .unwrap();
    let hole: Value = serde_json::from_str(json).unwrap();
    let radius = hole["radius"].as_f64().unwrap();
    let expected = (46.0 * 46.0 - std::f64::consts::PI * radius * radius) * 6.0;
    assert!((expected - volume).abs() < 1e-6);
    let gap = radius - f64::from(pilot) / 2.0;
    println!(
        "pilot {pilot} mm   bore {:.2} mm   radial gap {gap:+.2} mm",
        radius * 2.0
    );
    assert!(
        (gap - 0.20).abs() < 1e-6,
        "expected +0.20 mm, got {gap:+.2} mm"
    );
}
#[test]
fn pilot_16() {
    verify(16);
}
#[test]
fn pilot_22() {
    verify(22);
}
#[test]
fn pilot_30() {
    verify(30);
}
