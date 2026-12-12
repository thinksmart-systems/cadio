//! An ordinary STEP importer must be able to start at the product and reach the exported solid.
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

mod chamfer;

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
fn assembly_import_and_export_transfer_the_same_world_instances() {
    let tmp = super::support::TempDirGuard::new("step-assembly");
    let input = tmp.path("input.step");
    let output = tmp.path("output.step");
    // Both representation orders are legal. Here the second usage relates child to parent.
    let text = include_str!("../../../../fixtures/exchange/assembly-two-plates.step")
        .replace(
            "#334,#347)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#343)",
            "#347,#334)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#343)",
        )
        .replace("('','',#311,#312)", "('','',#312,#311)");
    let text = text
        .replace("PRODUCT('plate','plate'", "PRODUCT('plate',''")
        .replace("PRODUCT('root','root'", "PRODUCT('root',''");
    fs::write(&input, text).unwrap();
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_assembly","params":{"path":input}},
            {"id":"doc.export_step","params":{"path":output}}
        ]),
    );
    let subassembly = tmp.path("subassembly.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_subassembly","params":{"path":input}},
            {"id":"doc.export_step","params":{"path":subassembly}}
        ]),
    );
    for file in [&input, &output, &subassembly] {
        let assembly = cadio_exchange::read_assembly(file).unwrap();
        assert_eq!(assembly.instances.len(), 2);
        assert_eq!(
            assembly.instances[0].product_id,
            assembly.instances[1].product_id
        );
        let rotated = assembly
            .instances
            .iter()
            .find(|i| (i.placement.y - 40.0).abs() < 1e-8)
            .unwrap();
        assert!((rotated.placement.spin - 30.0).abs() < 1e-8);
        if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
            assert!(
                Command::new(reader)
                    .arg(file)
                    .args(["12", "4000", "30", "0", "0", "0", "40", "0"])
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }
}

#[test]
fn assembly_export_multiplies_nested_quantities_and_keeps_same_named_parts_distinct() {
    let tmp = super::support::TempDirGuard::new("step-quantity");
    let output = tmp.path("assembly.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"name":"plate","width":10,"height":10,"below":1,"above":1}},
            {"id":"doc.occurrence","params":{"definition":"f1","x":2,"quantity":2}},
            {"id":"doc.occurrence","params":{"definition":"f2","y":20,"spin":90,"quantity":2}},
            {"id":"doc.create_body","params":{"name":"plate","width":4,"height":4,"below":1,"above":1}},
            {"id":"doc.occurrence","params":{"definition":"f4","x":8}},
            {"id":"doc.export_step","params":{"path":output}}
        ]),
    );
    let assembly = cadio_exchange::read_assembly(&output).unwrap();
    let mut counts = BTreeMap::new();
    for instance in assembly.instances {
        assert_eq!(instance.name, "plate");
        *counts.entry(instance.product_id).or_insert(0) += 1;
        assert!(if (instance.placement.x - 8.0).abs() < 1e-8 {
            instance.placement.y.abs() < 1e-8
        } else {
            instance.placement.x.abs() < 1e-8 && (instance.placement.y - 22.0).abs() < 1e-8
        });
    }
    let mut counts: Vec<_> = counts.into_values().collect();
    counts.sort();
    assert_eq!(counts, [1, 4]);
    if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
        assert!(
            Command::new(reader)
                .arg(output)
                .args([
                    "30", "832", "0", "22", "0", "0", "22", "0", "0", "22", "0", "0", "22", "0",
                    "8", "0", "0"
                ])
                .status()
                .unwrap()
                .success()
        );
    }
}

#[test]
fn a_saved_native_subassembly_reuses_all_placed_copies_in_the_parent_frame() {
    let tmp = super::support::TempDirGuard::new("step-native-subassembly");
    let plates = tmp.path("plates.step");
    fs::write(
        &plates,
        include_bytes!("../../../../fixtures/exchange/assembly-two-plates.step"),
    )
    .unwrap();
    let source = tmp.path("plates.cadio");
    let direct = tmp.path("direct.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_assembly","params":{"path":plates}},
            {"id":"doc.occurrence","params":{"definition":"f1","x":7,"quantity":3}},
            {"id":"doc.occurrence","params":{"definition":"f4","y":10,"spin":90}},
            {"id":"doc.set_hidden","params":{"id":"f2","hidden":true}},
            {"id":"doc.save","params":{"path":source}},
            {"id":"doc.export_step","params":{"path":direct}}
        ]),
    );
    let linked = tmp.path("linked.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.save","params":{"path":tmp.path("link.cadio")}},
            {"id":"doc.link_component","params":{"definition":"plates","path":"plates.cadio","place":true}},
            {"id":"doc.export_step","params":{"path":linked}}
        ]),
    );
    let mounted = tmp.path("mounted.step");
    let report = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_subassembly","params":{"path":source,"x":100,"spin":90}},
            {"id":"observe.bom","params":{}},
            {"id":"doc.export_step","params":{"path":mounted}},
            {"id":"doc.set_hidden","params":{"id":"f1","hidden":false}},
            {"id":"doc.import_subassembly","params":{"path":source}},
            {"id":"observe.bom","params":{}}
        ]),
    );
    let imported = &report["steps"][0]["result"];
    assert_eq!(imported["occurrences"].as_array().unwrap().len(), 3);
    assert_eq!(imported["subassembly"]["occurrence_count"], 5);
    assert!((imported["volume"].as_f64().unwrap() - 10000.0).abs() < 1e-7);
    let bom = report["steps"][1]["result"].as_array().unwrap();
    assert_eq!(bom.len(), 1);
    assert_eq!(bom[0]["quantity"], 5);
    let repeated = &report["steps"][4]["result"];
    assert_eq!(imported["definitions"], json!(["f1"]));
    assert_eq!(repeated["definitions"], imported["definitions"]);
    assert!(imported.get("definition").is_none());
    let source_id = imported["subassembly"]["id"].as_str().unwrap();
    assert!(source_id.starts_with("subassembly:"));
    assert_eq!(repeated["subassembly"]["id"], source_id);
    let stacked = report["steps"][5]["result"].as_array().unwrap();
    assert_eq!(stacked.len(), 1);
    assert_eq!(stacked[0]["quantity"], 10);
    let local = [[30., 0.], [0., 40.], [0., 17.], [0., 17.], [0., 17.]];
    let parent = [[100., 30.], [60., 0.], [83., 0.], [83., 0.], [83., 0.]];
    for (file, centers) in [(direct, local), (linked, local), (mounted, parent)] {
        let assembly = cadio_exchange::read_assembly(&file).unwrap();
        assert_eq!(assembly.instances.len(), centers.len());
        let mut expected = centers.to_vec();
        for instance in &assembly.instances {
            assert_eq!(instance.product_id, assembly.instances[0].product_id);
            let at = instance.placement;
            let found = expected.iter().position(|[x, y]| {
                (at.x - x).abs() < 1e-8 && (at.y - y).abs() < 1e-8 && at.z.abs() < 1e-8
            });
            expected.remove(found.expect("placed copy in expected frame"));
        }
        if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
            let result = Command::new(reader)
                .arg(&file)
                .args(["30", "10000"])
                .args(
                    centers
                        .into_iter()
                        .flat_map(|[x, y]| [x, y, 0.])
                        .map(|n| n.to_string()),
                )
                .status()
                .unwrap();
            assert!(result.success(), "{}", file.display());
        }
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

#[test]
fn boolean_replays_direct_edits_when_the_tool_starts_cutting_and_after_reopen() {
    let tmp = super::support::TempDirGuard::new("edited-cut");
    let bound = tmp.path("bound.step");
    let after = tmp.path("after.step");
    let resized = tmp.path("resized.step");
    let saved = tmp.path("edited.cadio");
    // On the uncut plate the top is face index 5. A through cut adds four
    // walls before the caps, so replaying the index would push a hole wall.
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":20,"height":10,"below":1,"above":1}},
            {"id":"doc.create_body","params":{"width":4,"height":4,"below":1,"above":1}},
            {"id":"doc.place","params":{"id":"f2","x":14}},
            {"id":"doc.boolean","params":{"a":"f1","b":"f2","operation":"difference"}},
            {"id":"doc.set_parameter","params":{"name":"dx","expr":"14"}},
            {"id":"doc.bind_parameter","params":{"target":"h3.x","expr":"dx"}},
            {"id":"doc.offset_faces","params":{"id":"f3","faces":[5],"distance":1}},
            {"id":"doc.move_faces","params":{"id":"f3","faces":[5],"translation":[0,0,0.5]}},
            {"id":"doc.place","params":{"id":"f2","x":0}},
            {"id":"doc.export_step","params":{"id":"f3","path":after}},
            {"id":"doc.undo","params":{}},
            {"id":"doc.set_parameter","params":{"name":"dx","expr":"0"}},
            {"id":"doc.export_step","params":{"id":"f3","path":bound}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"height":15}}},
            {"id":"doc.export_step","params":{"id":"f3","path":resized}}
        ]),
    );
    for (file, expected) in [(after, 644.), (bound, 644.), (resized, 994.)] {
        let body = cadio_exchange::read_step(&file).unwrap().0;
        cadio_kernel::validate::validate(&body).unwrap();
        assert!((cadio_kernel::mass::volume(&body) - expected).abs() < 1e-8);
        check_transfer(&file, &["10", &expected.to_string(), "0", "0", "0.75"]);
    }
}

fn run_plan(dir: &Path, steps: Value) -> Value {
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
    serde_json::from_slice(&output.stdout).unwrap()
}

fn assert_boolean_step(file: &Path, faces: usize, volume: f64, center_x: f64) {
    let body = checked_step_solid(file, faces, volume, center_x);
    let center = cadio_kernel::mass::centroid(&body).unwrap();
    assert!((center.x - center_x).abs() < 1e-8);
}

fn checked_step_solid(file: &Path, faces: usize, volume: f64, center_x: f64) -> cadio_model::Body {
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
    body
}

#[test]
fn cut_follows_placed_operands_and_reopens_with_the_resized_plate_and_tilted_tool() {
    let tmp = super::support::TempDirGuard::new("placed-cut");
    let first = tmp.path("first.step");
    let resized = tmp.path("resized.step");
    let tilted = tmp.path("tilted.step");
    let reopened = tmp.path("reopened.step");
    let saved = tmp.path("cut.cadio");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":20,"height":10,"below":5,"above":5}},
            {"id":"doc.create_cylinder","params":{"radius":2,"height":24}},
            {"id":"doc.place","params":{"id":"f1","x":10}},
            {"id":"doc.place","params":{"id":"f2","x":13}},
            {"id":"doc.cut","params":{"target":"f1","tool":"f2"}},
            {"id":"doc.export_step","params":{"id":"f3","path":first}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"width":30}}},
            {"id":"doc.export_step","params":{"id":"f3","path":resized}},
            {"id":"doc.place","params":{"id":"f2","x":13,"tilt":15}},
            {"id":"doc.export_step","params":{"id":"f3","path":tilted}},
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
    // A circular bore removes a cylinder of length thickness / cos(tilt).
    for (file, plate, angle) in [
        (first, 2000., 0_f64),
        (resized, 3000., 0.),
        (tilted, 3000., 15.),
        (reopened, 3000., 15.),
    ] {
        let bore = std::f64::consts::PI * 4. * 10. / angle.to_radians().cos();
        let volume = plate - bore;
        let body = checked_step_solid(&file, 7, volume, (plate * 10. - bore * 13.) / volume);
        let (origin, axis, radius) = body
            .surfaces
            .iter()
            .find_map(|surface| match surface {
                cadio_model::SurfaceDef::Cylinder {
                    origin,
                    axis,
                    radius,
                } => Some((*origin, *axis, *radius)),
                _ => None,
            })
            .expect("bore wall");
        let mid = origin + axis * (-origin.z / axis.z);
        assert!(mid.distance(cadio_model::Point3::new(13., 0., 0.)) < 1e-8);
        assert!(
            (radius - 2.).abs() < 1e-8 && (axis.z.abs() - angle.to_radians().cos()).abs() < 1e-8
        );
    }
}

#[test]
fn cut_refuses_an_outside_tool_and_preserves_the_document_on_a_failed_rebuild() {
    use cadio_app::session::driver::Driver;

    let mut driver = Driver::new();
    driver
        .call(
            "doc.create_body",
            json!({"width":20,"height":10,"below":5,"above":5}),
        )
        .unwrap();
    driver
        .call("doc.create_cylinder", json!({"radius":2,"height":24}))
        .unwrap();
    driver.call("doc.place", json!({"id":"f2","x":30})).unwrap();
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let err = driver
        .call("doc.cut", json!({"target":"f1","tool":"f2"}))
        .expect_err("outside tool");
    assert!(err.to_string().contains("outside"), "{err}");
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );

    driver.call("doc.place", json!({"id":"f2","x":3})).unwrap();
    driver
        .call("doc.cut", json!({"target":"f1","tool":"f2"}))
        .unwrap();
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let err = driver
        .call("doc.place", json!({"id":"f2","x":30}))
        .expect_err("failed cut rebuild");
    assert!(err.to_string().contains("outside"), "{err}");
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );
    let err = driver
        .call("doc.delete_feature", json!({"id":"f2"}))
        .expect_err("keep the cut's source");
    assert!(err.to_string().contains("uses `f2`"), "{err}");
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );

    let body = driver
        .session()
        .features()
        .iter()
        .find(|f| f.id == "f3")
        .unwrap()
        .body
        .as_ref()
        .unwrap();
    let wall = body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            matches!(
                body.surface(f.surface),
                Some(cadio_model::SurfaceDef::Cylinder { .. })
            )
        })
        .expect("wall of the hole")
        .id
        .value();
    let filled = driver
        .call("doc.delete_faces", json!({"id":"f3","faces":[wall]}))
        .unwrap();
    assert!((filled.result["volume"].as_f64().unwrap() - 2000.).abs() < 1e-8);
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let err = driver
        .call("doc.place", json!({"id":"f2","x":2}))
        .expect_err("do not discard a direct edit");
    assert!(err.to_string().contains("direct edit"), "{err}");
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );
}

#[test]
fn imported_mitered_cylinder_and_cone_sector_keep_mass_under_rigid_placement() {
    use cadio_app::session::driver::Driver;
    use std::f64::consts::PI;

    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/exchange/mitered-sector.step");
    let tmp =
        TempDir(std::env::temp_dir().join(format!("cadio-mitered-sector-{}", std::process::id())));
    fs::create_dir_all(&tmp.0).unwrap();
    let moved = tmp.0.join("moved.step");
    let (body, unit) = cadio_exchange::read_step(&fixture).unwrap();
    let placed = body
        .rotated_about(cadio_model::Axis::Z, 28.)
        .rotated_about(cadio_model::Axis::X, 37.)
        .translated([17., -23., 41.]);
    cadio_exchange::write_step(&moved, &placed, unit).unwrap();
    // Quarter cone + quarter cylinder of height 2 + integral of x over the quarter disk.
    let volume = 3. * PI + 4.5 * PI + 9.;
    // Flat sides, quarter cone slant 5, cylindrical strip of height (2 + 3 cos θ), oblique lid.
    let area = 28.5 + 15. * PI / 4. + (3. * PI + 9.) + 9. * PI * 2_f64.sqrt() / 4.;
    assert!((cadio_kernel::mass::volume(&placed) - volume).abs() < 1e-6);
    assert!((cadio_kernel::mass::area(&placed) - area).abs() < 1e-6);
    // Integrate (x,y,z) between z = 3 + 4r/3 and z = 9 + r cos θ over the quarter disk.
    // These first moments divided by V give the centroid. The second triple is Rx(37) Rz(28)
    // applied to that point followed by the translation, computed independently of Body.
    let center = [27. + 81. * PI / 16., 27. + 81. / 8., 81. + 1809. * PI / 32.]
        .map(|moment| moment / volume);
    for (path, expected_center) in [
        (&fixture, center),
        (&moved, [17.6281298003, -26.4814579324, 48.3206560189]),
    ] {
        let mut driver = Driver::new();
        let result = driver
            .call("doc.import_step", json!({"path":path}))
            .unwrap()
            .result;
        assert!(
            (result["volume"].as_f64().unwrap() - volume).abs() < 1e-6,
            "{path:?}: {result}"
        );
        assert!(
            (result["area"].as_f64().unwrap() - area).abs() < 1e-6,
            "{path:?}: {result}"
        );
        let exported = tmp
            .0
            .join(path.file_name().unwrap())
            .with_extension("out.step");
        driver
            .call(
                "doc.export_step",
                json!({"id":result["id"], "path":exported}),
            )
            .unwrap();
        assert_product_solid(&exported);
        if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
            assert!(
                Command::new(reader)
                    .arg(&exported)
                    .arg("5")
                    .arg(volume.to_string())
                    .args(expected_center.map(|v| v.to_string()))
                    .status()
                    .unwrap()
                    .success(),
                "independent transfer: {exported:?}"
            );
        }
    }
}

#[test]
fn unsupported_sweep_preserves_instances_and_never_reports_partial_mass() {
    let tmp = super::support::TempDirGuard::new("step-mass");
    let input = tmp.path("sweep.step");
    // The same planar wall expressed as a linear sweep of a degree-one spline.
    // The STEP reader can place this face even though mass integration refuses it.
    let text = include_str!("../../../../fixtures/exchange/assembly-two-plates.step").replace(
        "#72=PLANE('',#71);",
        "#800=B_SPLINE_CURVE_WITH_KNOTS('',1,(#20,#28),.UNSPECIFIED.,.F.,.F.,(2,2),(0.,1.),.UNSPECIFIED.);\n\
         #72=SURFACE_OF_LINEAR_EXTRUSION('',#800,#66);",
    );
    fs::write(&input, text).unwrap();
    for command in ["doc.import_assembly", "doc.import_subassembly"] {
        let out = run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.create_body","params":{"width":10,"height":5,"below":1,"above":1}},
                {"id":"doc.occurrence","params":{"definition":"f1"}},
                {"id":command,"params":{"path":input}},
                {"id":"observe.bom","params":{}},
                {"id":"observe.report","params":{}}
            ]),
        );
        let steps = &out["steps"];
        let imported = &steps[2]["result"];
        assert_eq!(imported.get("volume"), Some(&Value::Null));
        assert_eq!(imported["mass_unavailable"].as_object().unwrap().len(), 2);
        let rows = steps[3]["result"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["volume"], 100.0);
        assert_eq!(rows[1]["quantity"], 2);
        assert!(
            rows[1]["mass_unavailable"]
                .as_str()
                .unwrap()
                .contains("swept face")
        );
        for key in ["volume", "area"] {
            assert_eq!(rows[1].get(key), Some(&Value::Null));
            assert_eq!(steps[4]["result"].get(key), Some(&Value::Null));
        }
    }
    let single = tmp.path("sweep-part.step");
    let assembly = cadio_exchange::read_assembly(&input).unwrap();
    cadio_exchange::write_step(&single, &assembly.instances[0].body, assembly.unit).unwrap();
    let out = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_step","params":{"path":single}}
        ]),
    );
    let part = &out["steps"][0]["result"];
    assert!(part["volume"].is_null() && part["area"].is_null());
    assert!(
        part["mass_unavailable"]
            .as_str()
            .unwrap()
            .contains("swept face")
    );
}

fn cube_step(side: f64) -> String {
    use cadio_kernel::{Limit, extrude};
    use cadio_model::{Profile, Tolerance, Unit};

    let half = Limit::offset(side / 2.);
    let body = extrude(
        &Profile::rectangle(side, side),
        half,
        half,
        Tolerance::default(),
    )
    .unwrap();
    cadio_exchange::step::step_text(&body, Unit::Millimetre).unwrap()
}

fn cube_with_void(side: f64, small: &str) -> String {
    // Prefix the inner shell's references to keep them disjoint.

    let inner = small
        .split_once("DATA;")
        .unwrap()
        .1
        .split_once("=MANIFOLD_SOLID_BREP")
        .unwrap()
        .0;
    let inner = inner.rsplit_once('#').unwrap().0.replace('#', "#80000");
    let inner_id = inner
        .lines()
        .find_map(|l| l.split_once("=CLOSED_SHELL").map(|v| v.0))
        .unwrap();
    let large = cube_step(side);
    let brep = large
        .lines()
        .find(|l| l.contains("=MANIFOLD_SOLID_BREP"))
        .unwrap();
    let (id, shell) = brep.split_once("=MANIFOLD_SOLID_BREP('',").unwrap();
    let outer = shell.trim_end_matches(");");
    large.replace(brep, &format!("{inner}#9000=ORIENTED_CLOSED_SHELL('',*,{inner_id},.F.);\n{id}=BREP_WITH_VOIDS('',{outer},(#9000));"))
}

#[test]
fn an_inverted_solid_cannot_hide_in_a_positive_total() {
    let tmp = super::support::TempDirGuard::new("step-inverted");
    let input = tmp.path("pair.step");
    fs::write(&input, cube_with_void(10., &cube_step(2.))).unwrap();
    let (mut body, unit) = cadio_exchange::read_step(&input).unwrap();
    // The inner shell now denotes a separate solid with an invalid orientation.
    for shell in &mut body.shells {
        shell.boundary = Some(cadio_model::SolidBoundary::Outer(shell.faces[0].id));
    }
    cadio_exchange::write_step(&input, &body, unit).unwrap();
    let out = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_step","params":{"path":input}},
            {"id":"observe.report","params":{}}
        ]),
    );
    for step in out["steps"].as_array().unwrap() {
        assert!(step["result"]["volume"].is_null());
        assert!(
            step["result"]["mass_unavailable"]
                .to_string()
                .contains("shell")
        );
    }
}

#[test]
fn enclosed_void_survives_save_reopen_and_assembly_placement() {
    let tmp = super::support::TempDirGuard::new("step-void");
    let source = cube_with_void(10., &cube_step(2.));
    let input = tmp.path("input.step");
    fs::write(&input, source).unwrap();
    let saved = tmp.path("box.cadio");
    let single = tmp.path("box.step");
    let placed = tmp.path("placed.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_step","params":{"path":input}},
            {"id":"doc.heal","params":{"id":"f1"}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.export_step","params":{"id":"f1","path":single}},
            {"id":"doc.occurrence","params":{"definition":"f1","x":25,"spin":90}},
            {"id":"doc.export_step","params":{"path":placed}}
        ]),
    );
    for (path, x) in [(single, "0"), (placed, "25")] {
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("BREP_WITH_VOIDS(").count(), 1);
        assert!(!text.contains("MANIFOLD_SOLID_BREP("));
        check_transfer(&path, &["12", "992", x, "0", "0", "--center-void"]);
    }
}

#[test]
fn a_round_rim_keeps_its_band_instead_of_a_whole_torus() {
    use cadio_kernel::{Limit, blend::fillet_edges, extrude, mass};
    use cadio_model::{CurveDef, Profile, Tolerance, Unit};
    let tmp = super::support::TempDirGuard::new("step-rim");
    let half = Limit::offset(5.);
    let tol = Tolerance::default();
    let mut boss = extrude(&Profile::circle(5.), half, half, tol).unwrap();
    boss.sweep = None;
    let input = tmp.path("rim.step");
    let output = tmp.path("out.step");
    let rims: Vec<_> = boss
        .edges
        .iter()
        .filter(|edge| matches!(boss.curve(edge.curve), Some(CurveDef::Circle { .. })))
        .collect();
    assert_eq!(rims.len(), 2);
    for rim in rims {
        let rounded = fillet_edges(&boss, &[rim.id], 1., tol).unwrap().body;
        let expected = mass::volume(&rounded);
        cadio_exchange::write_step(&input, &rounded, Unit::Millimetre).unwrap();
        check_band(&input, &output, 4, expected);
    }
}

#[test]
fn a_quarter_bend_has_a_full_tube_and_a_quarter_turn() {
    let tmp = super::support::TempDirGuard::new("quarter-bend");
    let input = tmp.path("bend.step");
    let bend = include_str!("../../../../fixtures/exchange/quarter-bend.step");
    fs::write(&input, bend).unwrap();
    // Radius 1 disk swept along a 90 degree arc of radius 5.
    let volume = 2.5 * std::f64::consts::PI.powi(2);
    check_band(&input, &tmp.path("out.step"), 3, volume);
    fs::write(&input, cube_with_void(20., bend)).unwrap();
    check_band(&input, &tmp.path("hollow.step"), 9, 8000. - volume);
}

fn check_band(input: &Path, output: &Path, faces: usize, expected: f64) {
    let out = run_plan(
        input.parent().unwrap(),
        json!([
            {"id":"doc.import_step","params":{"path":input}},
            {"id":"doc.export_step","params":{"id":"f1","path":output}}
        ]),
    );
    let actual = out["steps"][0]["result"]["volume"].as_f64().unwrap();
    assert!((actual - expected).abs() < 1e-6, "{actual} vs {expected}");
    check_transfer(output, &[&faces.to_string(), &expected.to_string()]);
    let restored = cadio_exchange::read_step(output).unwrap().0;
    assert!((cadio_kernel::mass::volume(&restored) - expected).abs() < 1e-6);
}

fn check_transfer(file: &Path, args: &[&str]) {
    if let Some(reader) = std::env::var_os("CADIO_STEP_READER") {
        let status = Command::new(reader).arg(file).args(args).status().unwrap();
        assert!(status.success(), "failed to transfer {}", file.display());
    }
}

#[test]
fn a_perpendicular_bore_keeps_the_cutter_radius_on_both_caps() {
    let tmp = super::support::TempDirGuard::new("bore-rims");
    let cut = tmp.path("cut.step");
    let raised = tmp.path("raised.step");
    let out = run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":70,"height":40,"below":4,"above":7}},
            {"id":"doc.fillet","params":{"id":"f1","radius":3}},
            {"id":"doc.create_cylinder","params":{"radius":4,"height":20}},
            {"id":"doc.place","params":{"id":"f2","x":0}},
            {"id":"doc.cut","params":{"target":"f1","tool":"f2"}},
            {"id":"doc.export_step","params":{"id":"f3","path":cut}},
            {"id":"doc.offset_faces","params":{"id":"f3","faces":[9],"distance":2}},
            {"id":"doc.export_step","params":{"id":"f3","path":raised}}
        ]),
    );
    let pi = std::f64::consts::PI;
    let area = 70. * 40. - (4. - pi) * 9. - pi * 16.;
    for (index, file, height, z) in [(4, cut, 11., "1.5"), (6, raised, 13., "2.5")] {
        let volume = area * height;
        check_transfer(&file, &["11", &volume.to_string(), "0", "0", z]);
        let measured = out["steps"][index]["result"]["volume"].as_f64().unwrap();
        assert!((measured - volume).abs() < 1e-8, "{measured} vs {volume}");
        let (body, _) = cadio_exchange::read_step(&file).unwrap();
        assert!((cadio_kernel::mass::volume(&body) - volume).abs() < 1e-8);
    }
}

#[test]
fn shared_products_keep_their_parents_and_local_placements_after_replay() {
    use cadio_exchange::step::{
        StepAssemblyChild as Child, StepAssemblyNode as Node, StepNestedAssembly,
        write_step_nested_assembly,
    };
    use cadio_kernel::{Limit, extrude};
    use cadio_model::{OccurrencePlacement as At, Profile, Tolerance, Unit};
    use std::sync::Arc;
    let tmp = super::support::TempDirGuard::new("step-tree");
    let input = tmp.path("source.step");
    let saved = tmp.path("tree.cadio");
    let body = extrude(
        &Profile::rectangle(2., 2.),
        Limit::offset(1.),
        Limit::offset(1.),
        Tolerance::default(),
    )
    .unwrap();
    let pin = Arc::new(Node::Part {
        name: "Pin".into(),
        body: Box::new(body),
        color_rgb: None,
    });
    let local = At {
        x: 4.,
        ..Default::default()
    };
    let cluster = Arc::new(Node::SubAssembly {
        name: "Cluster".into(),
        children: vec![Child {
            node: pin.clone(),
            placements: vec![local],
        }],
    });
    let rotated = At {
        spin: 90.,
        ..At::at_origin()
    };
    let source = StepNestedAssembly {
        name: "Fixture".into(),
        unit: Unit::Millimetre,
        children: vec![
            Child {
                node: cluster,
                placements: vec![At { x: 10., ..rotated }, At { x: 20., ..rotated }],
            },
            Child {
                node: pin,
                placements: vec![At::at_origin()],
            },
        ],
    };
    write_step_nested_assembly(&input, &source).unwrap();
    for command in ["doc.import_assembly", "doc.import_subassembly"] {
        run_plan(
            &tmp.path(""),
            json!([
                {"id":command,"params":{"path":input}},
                {"id":"doc.save","params":{"path":saved}}
            ]),
        );
        let output = tmp.path("delivered.step");
        run_plan(
            &tmp.path(""),
            json!([
                {"id":"doc.open","params":{"path":saved}},
                {"id":"doc.export_step","params":{"path":output}}
            ]),
        );
        let text = fs::read_to_string(&output).unwrap();
        assert_eq!(text.matches("=PRODUCT(").count(), 3);
        assert_eq!(text.matches("=NEXT_ASSEMBLY_USAGE_OCCURRENCE(").count(), 4);
        let parts = cadio_exchange::read_assembly(&output).unwrap().instances;
        assert_eq!(parts.len(), 3);
        assert!(
            parts
                .iter()
                .all(|p| p.product_id == parts[0].product_id && p.parents[0].name == "Fixture")
        );
        assert_eq!(parts.iter().filter(|p| p.parents.len() == 1).count(), 1);
        for x in [10., 20.] {
            let branch = parts
                .iter()
                .find(|p| p.parents.get(1).is_some_and(|f| f.placement.x == x))
                .unwrap();
            let parent = &branch.parents[1];
            assert_eq!(parent.name, "Cluster");
            assert!((parent.placement.spin - 90.).abs() < 1e-9);
            assert!(
                (branch.placement.x - x).abs() < 1e-9 && (branch.placement.y - 4.).abs() < 1e-9
            );
        }
        check_transfer(
            &output,
            &["18", "24", "0", "0", "0", "10", "4", "0", "20", "4", "0"],
        );
    }
    // Two copies of the fixture must not become one fixture with twice as many pins.
    let linked = tmp.path("linked.step");
    let edited = tmp.path("edited.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.save","params":{"path":saved}},
            {"id":"doc.link_component","params":{"path":"source.step","definition":"kit","place":true,"quantity":2,"x":100}},
            {"id":"doc.export_step","params":{"path":linked}},
            {"id":"doc.set_params","params":{"id":"kit#0","params":{"quantity":1}}},
            {"id":"doc.export_step","params":{"path":edited}}
        ]),
    );
    let text = fs::read_to_string(&linked).unwrap();
    assert_eq!(text.matches("=NEXT_ASSEMBLY_USAGE_OCCURRENCE(").count(), 6);
    for (file, expected) in [(linked, [3, 3]), (edited, [2, 3])] {
        let mut counts = std::collections::BTreeMap::new();
        for part in cadio_exchange::read_assembly(&file).unwrap().instances {
            *counts.entry(part.parents[1].usage.clone()).or_insert(0) += 1;
        }
        let mut actual: Vec<_> = counts.into_values().collect();
        actual.sort();
        assert_eq!(actual, expected);
    }
}

#[test]
fn a_product_can_hold_geometry_alongside_child_usages() {
    let tmp = super::support::TempDirGuard::new("step-mixed");
    let input = tmp.path("hybrid.step");
    let output = tmp.path("assembly.step");
    let source = include_str!("../../../../fixtures/exchange/assembly-two-plates.step")
        .replace("'assembly',(#310,#311)", "'assembly',(#153,#310,#311)");
    fs::write(&input, source).unwrap();
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.import_assembly","params":{"path":input}},
            {"id":"doc.export_step","params":{"path":output}}
        ]),
    );
    let assembly = cadio_exchange::read_assembly(&output).unwrap();
    assert_eq!(assembly.instances.len(), 3);
    assert!(
        assembly
            .instances
            .iter()
            .any(|part| part.placement == Default::default())
    );
    check_transfer(
        &output,
        &["18", "6000", "0", "0", "0", "30", "0", "0", "0", "40", "0"],
    );
}

#[test]
fn a_direct_edit_keeps_the_whole_bore_inside_the_plate() {
    use cadio_app::session::driver::Driver;

    let mut driver = Driver::new();
    for (command, params) in [
        (
            "doc.create_body",
            json!({"width":20,"height":10,"below":5,"above":5}),
        ),
        ("doc.create_cylinder", json!({"radius":2,"height":24})),
        ("doc.place", json!({"id":"f2","x":7})),
        ("doc.cut", json!({"target":"f1","tool":"f2"})),
    ] {
        driver.call(command, params).unwrap();
    }
    let before = driver.call("observe.document", json!({})).unwrap().result;
    // At x=7 the nearest side is 3 mm away. Contact, crossing and
    // jumping clear of that side would all require a topology change.
    for (command, params) in [
        (
            "doc.offset_faces",
            json!({"id":"f3","faces":[2],"distance":-1}),
        ),
        (
            "doc.offset_faces",
            json!({"id":"f3","faces":[2],"distance":-2}),
        ),
        (
            "doc.move_faces",
            json!({"id":"f3","faces":[2],"translation":[8,0,0]}),
        ),
        (
            "doc.offset_faces",
            json!({"id":"f3","faces":[4],"distance":-1.5}),
        ),
    ] {
        let error = driver.call(command, params).expect_err("lost clearance");
        assert!(error.to_string().contains("circular opening"), "{error}");
        assert_eq!(
            driver.call("observe.document", json!({})).unwrap().result,
            before
        );
    }
    driver
        .call(
            "doc.offset_faces",
            json!({"id":"f3","faces":[2],"distance":-0.9}),
        )
        .unwrap();
    let tmp = super::support::TempDirGuard::new("edited-rim");
    let file = tmp.path("bore.step");
    driver
        .call("doc.export_step", json!({"id":"f3","path":file}))
        .unwrap();
    let bore = std::f64::consts::PI * 2.9_f64.powi(2) * 10.;
    checked_step_solid(&file, 7, 2000. - bore, -7. * bore / (2000. - bore));
}

#[test]
fn a_direct_edit_cannot_merge_adjacent_bores_by_crossing_their_rims() {
    use cadio_app::session::driver::Driver;
    let mut driver = Driver::new();
    driver
        .call(
            "doc.create_body",
            json!({"width":20,"height":10,"below":5,"above":5}),
        )
        .unwrap();
    for (stock, tool, x) in [("f1", "f2", 3), ("f3", "f4", -3)] {
        driver
            .call("doc.create_cylinder", json!({"radius":2,"height":24}))
            .unwrap();
        driver.call("doc.place", json!({"id":tool,"x":x})).unwrap();
        driver
            .call("doc.cut", json!({"target":stock,"tool":tool}))
            .unwrap();
    }
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let edit = |distance: f64| json!({"id":"f5","faces":[2],"distance":distance});
    let error = driver
        .call("doc.offset_faces", edit(-2.2))
        .expect_err("overlapping holes");
    assert!(error.to_string().contains("circular opening"), "{error}");
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );
    driver.call("doc.offset_faces", edit(-1.9)).unwrap();
    let body = driver
        .session()
        .features()
        .last()
        .unwrap()
        .body
        .as_deref()
        .unwrap();
    let mut radii: Vec<_> = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .filter_map(|face| match body.surface(face.surface)? {
            cadio_model::SurfaceDef::Cylinder { radius, .. } => Some(*radius),
            _ => None,
        })
        .collect();
    radii.sort_by(f64::total_cmp);
    assert_eq!(radii.len(), 2);
    assert!((radii[0] - 2.).abs() < 1e-9 && (radii[1] - 3.9).abs() < 1e-9);
}

#[test]
fn a_bore_edit_follows_the_tool_and_survives_parameter_replay_and_reopening() {
    let tmp = super::support::TempDirGuard::new("edited-bore");
    let moved = tmp.path("moved.step");
    let resized = tmp.path("resized.step");
    let reopened = tmp.path("reopened.step");
    let saved = tmp.path("edited.cadio");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":20,"height":10,"below":5,"above":5}},
            {"id":"doc.create_cylinder","params":{"radius":2,"height":24}},
            {"id":"doc.place","params":{"id":"f2","x":2}},
            {"id":"doc.cut","params":{"target":"f1","tool":"f2"}},
            {"id":"doc.set_parameter","params":{"name":"tool_radius","expr":"2"}},
            {"id":"doc.bind_parameter","params":{"target":"h2.radius","expr":"tool_radius"}},
            {"id":"doc.offset_faces","params":{"id":"f3","faces":[2],"distance":0.5}},
            {"id":"doc.move_faces","params":{"id":"f3","faces":[2],"translation":[1,0,0]}},
            {"id":"doc.place","params":{"id":"f2","x":3}},
            {"id":"doc.export_step","params":{"id":"f3","path":moved}},
            {"id":"doc.set_parameter","params":{"name":"tool_radius","expr":"3"}},
            {"id":"doc.export_step","params":{"id":"f3","path":resized}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"width":24}}},
            {"id":"doc.export_step","params":{"id":"f3","path":reopened}}
        ]),
    );
    for (file, plate, radius) in [
        (moved, 2000., 1.5),
        (resized, 2000., 2.5),
        (reopened, 2400., 2.5),
    ] {
        let bore = std::f64::consts::PI * radius * radius * 10.;
        let volume = plate - bore;
        checked_step_solid(&file, 7, volume, -4. * bore / volume);
    }
}

#[test]
fn a_bore_edit_that_would_close_the_hole_refuses_the_tool_resize_atomically() {
    use cadio_app::session::driver::Driver;
    let mut driver = Driver::new();
    for (command, params) in [
        (
            "doc.create_body",
            json!({"width":20,"height":10,"below":5,"above":5}),
        ),
        ("doc.create_cylinder", json!({"radius":2,"height":24})),
        ("doc.place", json!({"id":"f2","x":0})),
        (
            "doc.boolean",
            json!({"a":"f1","b":"f2","operation":"difference"}),
        ),
        (
            "doc.offset_faces",
            json!({"id":"f3","faces":[2],"distance":1}),
        ),
        (
            "doc.move_faces",
            json!({"id":"f3","faces":[2],"translation":[2,0,0]}),
        ),
    ] {
        driver.call(command, params).unwrap();
    }
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let undo = driver.session().undo_depth();
    let missing = driver
        .call("doc.place", json!({"id":"f2","x":25}))
        .expect_err("lost bore");
    assert!(
        missing.to_string().contains("no unique surviving face"),
        "{missing}"
    );
    // The raw tool still fits, but the moved wall would cross the side.
    let crossing = driver
        .call("doc.place", json!({"id":"f2","x":7.5}))
        .expect_err("lost clearance on replay");
    assert!(
        crossing.to_string().contains("circular opening"),
        "{crossing}"
    );
    let resize = |radius| json!({"id":"f2","params":{"radius":radius}});
    let error = driver
        .call("doc.set_params", resize(1))
        .expect_err("bore collapses");
    assert!(error.to_string().contains("radius"), "{error}");
    assert_eq!(driver.session().undo_depth(), undo);
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );
    driver.call("doc.set_params", resize(3)).unwrap();
    let volume = driver
        .session()
        .document_feature("f3")
        .unwrap()
        .volume()
        .unwrap();
    assert!((volume - (2000. - 40. * std::f64::consts::PI)).abs() < 1e-8);
}

#[test]
fn rounded_plate_rebuilds_its_moved_sides_caps_and_tangent_corners() {
    let tmp = super::support::TempDirGuard::new("rounded-plate");
    let changed = tmp.path("changed.step");
    let resized = tmp.path("resized.step");
    let saved = tmp.path("plate.cadio");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":20,"height":10,"below":5,"above":5}},
            {"id":"doc.fillet","params":{"id":"f1","radius":1.5}},
            {"id":"doc.offset_faces","params":{"id":"f1","faces":[2],"distance":1}},
            {"id":"doc.move_faces","params":{"id":"f1","faces":[9],"translation":[0,0,2]}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"width":24}}},
            {"id":"doc.export_step","params":{"id":"f1","path":changed}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.fillet","params":{"id":"f1","radius":2}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"height":12}}},
            {"id":"doc.export_step","params":{"id":"f1","path":resized}}
        ]),
    );
    for (file, height, radius) in [(changed, 10., 1.5), (resized, 12., 2.)] {
        let volume = (25. * height - (4. - std::f64::consts::PI) * radius * radius) * 12.;
        let body = cadio_exchange::read_step(&file).unwrap().0;
        cadio_kernel::validate::validate(&body).unwrap();
        assert_eq!(body.face_count(), 10);
        assert!((cadio_kernel::mass::volume(&body) - volume).abs() < 1e-8);
        check_transfer(&file, &["10", &volume.to_string(), "0.5", "0", "1"]);
    }
}

#[test]
fn rounded_plate_refuses_a_resize_that_cannot_keep_both_corner_radii() {
    use cadio_app::session::driver::Driver;
    let mut driver = Driver::new();
    for (command, params) in [
        (
            "doc.create_body",
            json!({"width":20,"height":10,"below":5,"above":5}),
        ),
        ("doc.fillet", json!({"id":"f1","radius":2})),
        (
            "doc.offset_faces",
            json!({"id":"f1","faces":[2],"distance":-2}),
        ),
    ] {
        driver.call(command, params).unwrap();
    }
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let undo = driver.session().undo_depth();
    // Five millimetres would fit the rounds without the two-millimetre push.
    driver
        .call("doc.set_params", json!({"id":"f1","params":{"width":5}}))
        .expect_err("corners would overlap");
    assert_eq!(driver.session().undo_depth(), undo);
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );
    driver.call("doc.undo", json!({})).unwrap();
    driver
        .call("doc.set_params", json!({"id":"f1","params":{"width":5}}))
        .unwrap();
    let plate = driver.session().document_feature("f1").unwrap();
    assert!(
        (plate.volume().unwrap() - (50. - (4. - std::f64::consts::PI) * 4.) * 10.).abs() < 1e-8
    );
}

#[test]
fn a_bore_on_an_edited_plate_keeps_the_extra_material_after_replay() {
    let tmp = super::support::TempDirGuard::new("shifted-bore");
    let saved = tmp.path("bore.cadio");
    let file = tmp.path("resized.step");
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.create_body","params":{"width":20,"height":10,"below":5,"above":5}},
            {"id":"doc.move_faces","params":{"id":"f1","faces":[1],"translation":[2,0,0]}},
            {"id":"doc.fillet","params":{"id":"f1","radius":1.5}},
            {"id":"doc.cut_hole","params":{"id":"f1","radius":2}},
            {"id":"doc.save","params":{"path":saved}}
        ]),
    );
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"width":24}}},
            {"id":"doc.fillet","params":{"id":"f1","radius":2}},
            {"id":"doc.export_step","params":{"id":"f1","path":file}}
        ]),
    );
    let plate = 2600. - 40. * (4. - std::f64::consts::PI);
    let volume = plate - 40. * std::f64::consts::PI;
    checked_step_solid(&file, 11, volume, plate / volume);
}

mod oriented_plate;
#[test]
fn edits_after_drilling_survive_a_plate_and_hole_resize() {
    use cadio_app::session::driver::Driver;
    let tmp = super::support::TempDirGuard::new("edited-drill");
    let file = tmp.path("resized.step");
    let saved = tmp.path("plate.cadio");
    let mut driver = Driver::new();
    for (command, params) in [
        (
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        ),
        ("doc.fillet", json!({"id":"f1","radius":3})),
        ("doc.cut_hole", json!({"id":"f1","radius":4,"hole_x":10})),
        (
            "doc.offset_faces",
            json!({"id":"f1","faces":[4],"distance":2}),
        ),
        (
            "doc.offset_faces",
            json!({"id":"f1","faces":[2],"distance":1}),
        ),
        (
            "doc.move_faces",
            json!({"id":"f1","faces":[2],"translation":[2,0,0]}),
        ),
    ] {
        driver.call(command, params).unwrap();
    }
    let before = driver.call("observe.document", json!({})).unwrap().result;
    let depth = driver.session().undo_depth();
    driver
        .call("doc.set_params", json!({"id":"f1","params":{"radius":1}}))
        .expect_err("the inward offset would close the bore");
    assert_eq!(driver.session().undo_depth(), depth);
    assert_eq!(
        driver.call("observe.document", json!({})).unwrap().result,
        before
    );
    driver
        .call("doc.set_params", json!({"id":"f1","params":{"width":70}}))
        .unwrap();
    driver.call("doc.save", json!({"path":saved})).unwrap();
    run_plan(
        &tmp.path(""),
        json!([
            {"id":"doc.open","params":{"path":saved}},
            {"id":"doc.set_params","params":{"id":"f1","params":{"radius":5}}},
            {"id":"doc.export_step","params":{"id":"f1","path":file}}
        ]),
    );
    let pi = std::f64::consts::PI;
    let plate = (72. * 36. - (4. - pi) * 9.) * 8.;
    let bore = 16. * pi * 8.;
    let volume = plate - bore;
    checked_step_solid(&file, 11, volume, (plate - 12. * bore) / volume);
}
