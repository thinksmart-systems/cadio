//! An ordinary STEP importer must be able to start at the product and reach the exported solid.
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// Follow Part 21 entity references, independently of Cadio's geometry-first reader.
fn references(record: &str) -> impl Iterator<Item = &str> {
    record.split('#').skip(1).map(|tail| {
        let end = tail
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(tail.len());
        &tail[..end]
    })
}

fn assert_product_solid(path: &Path) {
    let text = fs::read_to_string(path).unwrap();
    let records: BTreeMap<_, _> = text
        .lines()
        .filter_map(|line| line.strip_prefix('#')?.split_once('='))
        .collect();
    let roots: Vec<_> = records
        .values()
        .filter(|record| record.starts_with("SHAPE_DEFINITION_REPRESENTATION("))
        .collect();
    assert_eq!(
        roots.len(),
        1,
        "{} must have one product shape",
        path.display()
    );
    let linked: Vec<_> = references(roots[0]).map(|key| records[key]).collect();
    assert_eq!(linked.len(), 2);
    let mut product = linked[0];
    for kind in [
        "PRODUCT_DEFINITION_SHAPE(",
        "PRODUCT_DEFINITION(",
        "PRODUCT_DEFINITION_FORMATION(",
        "PRODUCT(",
    ] {
        assert!(product.starts_with(kind), "expected {kind}, got {product}");
        product = records[references(product).next().unwrap()];
    }
    assert!(linked[1].starts_with("ADVANCED_BREP_SHAPE_REPRESENTATION("));
    let items: Vec<_> = references(linked[1]).map(|key| records[key]).collect();
    assert!(items.iter().any(|s| s.starts_with("MANIFOLD_SOLID_BREP(")));
    let context = items.last().unwrap();
    assert!(context.contains("GEOMETRIC_REPRESENTATION_CONTEXT(3)"));
    assert!(context.contains("GLOBAL_UNIT_ASSIGNED_CONTEXT("));
}

#[test]
fn single_part_export() {
    let root = std::env::temp_dir().join(format!("cadio-step-transfer-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let tmp = TempDir(root);
    let plate = tmp.0.join("plate.step");
    let bored = tmp.0.join("bored.step");
    let plan = tmp.0.join("plan.json");
    fs::write(
        &plan,
        json!({"allow_paths": [tmp.0], "steps": [
            {"id":"doc.create_body","params":{"width":40,"height":24,"below":5,"above":5}},
            {"id":"doc.export_step","params":{"id":"f1","path":plate}},
            {"id":"doc.cut_hole","params":{"id":"f1","radius":4}},
            {"id":"doc.export_step","params":{"id":"f1","path":bored}}
        ]})
        .to_string(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cadio"))
        .args(["run", plan.to_str().unwrap()])
        .env("CADIO_DATA_HOME", &tmp.0)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["ok"], true, "{report}");
    for (file, faces, volume) in [
        (plate, 6, 9600.0),
        (bored, 7, 9600.0 - 160.0 * std::f64::consts::PI),
    ] {
        if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
            let status = Command::new(reader)
                .arg(&file)
                .arg(faces.to_string())
                .arg(volume.to_string())
                .status()
                .expect("run independent STEP reader");
            assert!(
                status.success(),
                "default STEP root transfer failed for {}",
                file.display()
            );
        }
        assert_product_solid(&file);
        let (body, _) = cadio_exchange::read_step(&file).unwrap();
        assert_eq!(body.face_count(), faces);
        cadio_kernel::validate::validate(&body).unwrap();
        assert!((cadio_kernel::mass::volume(&body) - volume).abs() < 1e-5);
    }
}

#[test]
fn partial_revolves_remain_solids_after_edit_save_and_reopen() {
    let root = std::env::temp_dir().join(format!("cadio-partial-revolve-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let tmp = TempDir(root);
    let saved = tmp.0.join("turn.cadio");
    let quarter = tmp.0.join("quarter.step");
    let half = tmp.0.join("half.step");
    run_plan(
        &tmp.0,
        json!([
            {"id":"doc.revolve","params":{"inner":1,"outer":3,"height":4,"axis":"z","angle":90}},
            {"id":"doc.export_step","params":{"id":"f1","path":quarter}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"angle":-180}}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    run_plan(
        &tmp.0,
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.export_step","params":{"id":"f1","path":half}}
        ]),
    );
    for (file, volume) in [
        (quarter, 8.0 * std::f64::consts::PI),
        (half, 16.0 * std::f64::consts::PI),
    ] {
        assert_product_solid(&file);
        let (body, _) = cadio_exchange::read_step(&file).unwrap();
        cadio_kernel::validate::validate(&body).unwrap();
        assert_eq!(body.face_count(), 6);
        assert!((cadio_kernel::mass::volume(&body) - volume).abs() < 1e-8);
        if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
            let checked = Command::new(reader)
                .arg(&file)
                .arg("6")
                .arg(volume.to_string())
                .status()
                .expect("run independent STEP reader");
            assert!(
                checked.success(),
                "partial revolve transfer failed for {}",
                file.display()
            );
        }
    }
}

#[test]
fn boolean_uses_the_placed_tool() {
    let tmp = super::support::TempDirGuard::new("boolean-placed");
    let separated = tmp.path("no-cut.step");
    let notched = tmp.path("notched.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":20,"height":10,"below":1,"above":1}},
            {"id":"doc.create_body","params":{"width":4,"height":2,"below":1,"above":1}},
            {"id":"doc.place","params":{"id":"f1","x":5}},
            {"id":"doc.place","params":{"id":"f2","x":17}},
            {"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"difference"}},
            {"id":"doc.export_step","params":{"id":"f3","path":separated}},
            {"id":"doc.place","params":{"id":"f2","x":14.5,"spin":90}},
            {"id":"doc.export_step","params":{"id":"f3","path":notched}}
        ]),
    );
    assert_boolean_step(&separated, 6, 400.0, 5.0);
    // The rotated tool overlaps by 1.5 × 4 × 2 mm at x = 14.25 mm.
    assert_boolean_step(&notched, 10, 388.0, (400.0 * 5.0 - 12.0 * 14.25) / 388.0);
}

#[test]
fn boolean_rebuilds_when_an_operand_changes_and_reopens() {
    let tmp = super::support::TempDirGuard::new("boolean-rebuild");
    let before = tmp.path("before.step");
    let after = tmp.path("after.step");
    let reopened = tmp.path("reopened.step");
    let saved = tmp.path("boolean.cadio");

    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":20,"height":10,"below":1,"above":1}},
            {"id":"doc.create_body","params":{"width":4,"height":4,"below":1,"above":1}},
            {"id":"doc.place","params":{"id":"f2","x":0}},
            {"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"difference"}},
            {"id":"doc.export_step","params":{"id":"f3","path":before}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"height":15}}},
            {"id":"doc.export_step","params":{"id":"f3","path":after}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.export_step","params":{"id":"f3","path":reopened}}
        ]),
    );
    assert_boolean_step(&before, 10, 368.0, 0.0);
    for file in [after, reopened] {
        assert_boolean_step(&file, 10, 568.0, 0.0);
    }
}

fn run_plan(dir: &Path, steps: Value) {
    let plan = dir.join("plan.json");
    fs::write(
        &plan,
        json!({"allow_paths":[dir],"steps":steps}).to_string(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cadio"))
        .args(["run", plan.to_str().unwrap()])
        .env("CADIO_DATA_HOME", dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_boolean_step(file: &Path, faces: usize, volume: f64, center_x: f64) {
    if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
        let status = Command::new(reader)
            .arg(file)
            .args([
                faces.to_string(),
                volume.to_string(),
                center_x.to_string(),
                "0".to_owned(),
                "0".to_owned(),
            ])
            .status()
            .expect("run independent STEP reader");
        assert!(
            status.success(),
            "incorrect Boolean solid in {}",
            file.display()
        );
    }
    let (body, _) = cadio_exchange::read_step(file).unwrap();
    cadio_kernel::validate::validate(&body).unwrap();
    assert_eq!(body.face_count(), faces);
    assert!((cadio_kernel::mass::volume(&body) - volume).abs() < 1e-8);
    let center = cadio_kernel::mass::centroid(&body).unwrap();
    assert!((center.x - center_x).abs() < 1e-8);
}
