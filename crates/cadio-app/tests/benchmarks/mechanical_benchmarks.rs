//! End-to-end public-interface tests for the manufacturable mechanical assembly benchmarks.
//!
//! Three saved documents under `examples/benchmarks/`:
//! - `nema17_bracket.cadio`
//! - `flanged_coupling.cadio`
//! - `enclosure_shell.cadio`
//!
//! and five Stage 1 graduation benchmarks authored in memory, each exercising a Stage 1 closure
//! (STEP interop, unified booleans + blends + shelling, external sub-assemblies, production
//! drawing sheets, and sketch closure into a solid).
//!
//! Each benchmark is verified against:
//! 1. Canonical `# cadio-document 2` generation via real `Session` + `doc.save` (`ParamCheck::Strict`)
//! 2. Standalone headless execution via `cadio run <benchmark>.cadio` and `program::replay`
//! 3. Real STEP (`ISO-10303-21;` + `read_step` round-trip) and STL (ASCII + binary + closed-mesh) export
//! 4. Parametric edit plans via `cadio run <edit_plan.json> --base <benchmark>.cadio`,
//!    verifying exact identity-level `diff`, valid `patch` (`base_digest`, `drift == []`),
//!    and clean application via `doc.apply_patch`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::{HandleInfo, ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_model::Document;
use serde_json::{Value, json};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "cadio-benchmarks-{tag}-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonicalize repo root")
}

fn benchmark_path(name: &str) -> PathBuf {
    repo_root()
        .join("examples")
        .join("benchmarks")
        .join(format!("{name}.cadio"))
}

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn run_cadio_cli(cwd: &Path, data_home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cadio"))
        .args(args)
        .current_dir(cwd)
        .env("CADIO_DATA_HOME", data_home)
        .output()
        .expect("execute cadio binary")
}

fn parse_stdout_json(output: &Output) -> Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|err| {
        panic!(
            "expected valid JSON on stdout ({err}); stdout={stdout:?}; stderr={:?}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn call_strict(registry: &Registry, session: &mut Session, id: &str, params: Value) -> Value {
    let ui = UiSnapshot::default();
    registry
        .call(id, params, session, &ui)
        .unwrap_or_else(|err| panic!("command `{id}` failed: {err}"))
        .result
}

fn save_session_via_doc_save(
    registry: &Registry,
    session: &mut Session,
    dir: &Path,
    filename: &str,
) -> String {
    let path = dir.join(filename);
    let path_str = path.to_string_lossy().into_owned();
    program::with_data_dir(dir, || {
        call_strict(registry, session, "doc.save", json!({ "path": path_str }));
    });
    std::fs::read_to_string(&path).expect("read saved .cadio file")
}

fn nema17_bracket_constraints(foot_length: f64) -> Value {
    json!([
        {"kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0},
        {"kind": "horizontal", "segment": 0},
        {"kind": "distance", "a": 0, "b": 1, "value": foot_length},
        {"kind": "perpendicular", "a": 0, "b": 1},
        {"kind": "distance", "a": 1, "b": 2, "value": 6.0},
        {"kind": "parallel", "a": 0, "b": 2},
        {"kind": "perpendicular", "a": 2, "b": 3},
        {"kind": "distance", "a": 3, "b": 4, "value": 42.3},
        {"kind": "horizontal", "segment": 4},
        {"kind": "distance", "a": 4, "b": 5, "value": 6.0},
        {"kind": "vertical", "segment": 5},
    ])
}

fn build_nema17_bracket_document(dir: &Path) -> String {
    let registry = strict_registry();
    let mut session = Session::new();
    session.set_name("NEMA-17 Mounting Bracket".to_owned());

    // f1: L-bracket frame (42.3 mm wide, 42.3 mm foot, 48.3 mm vertical flange, 6.0 mm wall)
    let f1 = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "xy",
            "points": [
                [0.0, 0.0],
                [41.0, 0.6],
                [41.5, 6.4],
                [6.4, 5.7],
                [5.8, 47.5],
                [-0.4, 48.9]
            ],
            "below": 21.15,
            "above": 21.15,
            "name": "L-Bracket Frame"
        }),
    )["id"]
        .as_str()
        .expect("f1 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.set_constraints",
        json!({
            "id": f1,
            "constraints": nema17_bracket_constraints(42.3),
        }),
    );

    call_strict(
        &registry,
        &mut session,
        cadio_model::commands::FILLET,
        json!({
            "id": f1,
            "radius": 1.5,
        }),
    );

    // f2: NEMA-17 42.3 x 42.3 x 5.0 mm faceplate with centered Ø22.0 mm pilot bore
    let f2 = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({
            "width": 42.3,
            "height": 42.3,
            "below": 2.5,
            "above": 2.5,
            "name": "NEMA-17 Pilot Faceplate"
        }),
    )["id"]
        .as_str()
        .expect("f2 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.cut_hole",
        json!({
            "id": f2,
            "radius": 11.0,
        }),
    );

    call_strict(
        &registry,
        &mut session,
        "doc.place",
        json!({
            "id": f2,
            "x": -2.5,
            "y": 27.15,
            "z": 0.0,
            "spin": 0.0,
            "tilt": 0.0,
            "roll": 90.0
        }),
    );

    // f3: M3 x 10 mm socket cap fastener definition (hidden), placed 4x at 31.0 mm bolt pattern
    let f3 = call_strict(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({
            "radius": 1.5,
            "height": 10.0,
            "name": "M3x10 Mounting Bolt"
        }),
    )["id"]
        .as_str()
        .expect("f3 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.set_hidden",
        json!({ "id": f3, "hidden": true }),
    );

    for (y, z) in [(42.65, 15.5), (11.65, 15.5), (11.65, -15.5), (42.65, -15.5)] {
        call_strict(
            &registry,
            &mut session,
            "doc.occurrence",
            json!({
                "definition": f3,
                "x": -0.5,
                "y": y,
                "z": z,
                "spin": 0.0,
                "tilt": 0.0,
                "roll": 90.0,
                "quantity": 1
            }),
        );
    }

    save_session_via_doc_save(&registry, &mut session, dir, "nema17_bracket.cadio")
}

fn build_flanged_coupling_document(dir: &Path) -> String {
    let registry = strict_registry();
    let mut session = Session::new();
    session.set_name("Flanged Shaft Coupling".to_owned());

    // f1: Revolved chamfered coupling flange (Ø64 mm -> Ø56 mm OD, 10 mm thick, Ø20 mm bore)
    call_strict(
        &registry,
        &mut session,
        "doc.revolve",
        json!({
            "inner": 10.0,
            "outer": 32.0,
            "top": 28.0,
            "height": 10.0,
            "axis": "z",
            "angle": 360.0,
            "name": "Coupling Flange"
        }),
    );

    // f2: Coaxial revolved hub collar (Ø36 mm OD, 20 mm tall, Ø20 mm bore)
    let f2 = call_strict(
        &registry,
        &mut session,
        "doc.revolve",
        json!({
            "inner": 10.0,
            "outer": 18.0,
            "top": 18.0,
            "height": 20.0,
            "axis": "z",
            "angle": 360.0,
            "name": "Hub Collar"
        }),
    )["id"]
        .as_str()
        .expect("f2 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.place",
        json!({
            "id": f2,
            "x": 0.0,
            "y": 0.0,
            "z": 10.0,
            "spin": 0.0,
            "tilt": 0.0,
            "roll": 0.0
        }),
    );

    // f3: Drive shaft definition (Ø19.9 mm for 0.05 mm radial slip fit, 50 mm length), placed as f4
    let f3 = call_strict(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({
            "radius": 9.95,
            "height": 50.0,
            "name": "Drive Shaft Ø19.9"
        }),
    )["id"]
        .as_str()
        .expect("f3 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.set_hidden",
        json!({ "id": f3, "hidden": true }),
    );

    let f4 = call_strict(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({
            "definition": f3,
            "x": 0.0,
            "y": 0.0,
            "z": 15.0,
            "spin": 0.0,
            "tilt": 0.0,
            "roll": 0.0,
            "quantity": 1
        }),
    )["id"]
        .as_str()
        .expect("f4 id")
        .to_owned();

    // f5: M6 flange bolt definition, placed 4x on Ø48.0 mm bolt circle (R = 24.0 mm)
    let f5 = call_strict(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({
            "radius": 3.0,
            "height": 16.0,
            "name": "M6x16 Flange Bolt"
        }),
    )["id"]
        .as_str()
        .expect("f5 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.set_hidden",
        json!({ "id": f5, "hidden": true }),
    );

    for (x, y) in [(24.0, 0.0), (0.0, 24.0), (-24.0, 0.0), (0.0, -24.0)] {
        call_strict(
            &registry,
            &mut session,
            "doc.occurrence",
            json!({
                "definition": f5,
                "x": x,
                "y": y,
                "z": 5.0,
                "spin": 0.0,
                "tilt": 0.0,
                "roll": 0.0,
                "quantity": 1
            }),
        );
    }

    // f10: Declared shaft-to-bore slip fit (0.05 mm ± 0.01 mm)
    call_strict(
        &registry,
        &mut session,
        cadio_model::commands::FIT,
        json!({
            "a": "f1",
            "b": f4,
            "declared": 0.05,
            "tolerance": 0.01
        }),
    );

    save_session_via_doc_save(&registry, &mut session, dir, "flanged_coupling.cadio")
}

fn rect_constraints_centered(width: f64, height: f64) -> Value {
    json!([
        {"kind": "fixed", "vertex": 0, "x": -0.5 * width, "y": -0.5 * height},
        {"kind": "horizontal", "segment": 0},
        {"kind": "vertical", "segment": 1},
        {"kind": "horizontal", "segment": 2},
        {"kind": "vertical", "segment": 3},
        {"kind": "distance", "a": 0, "b": 1, "value": width},
        {"kind": "distance", "a": 1, "b": 2, "value": height},
    ])
}

fn build_enclosure_shell_document(dir: &Path) -> String {
    let registry = strict_registry();
    let mut session = Session::new();
    session.set_name("Electronics Enclosure Shell".to_owned());

    // f1: Parametric outer enclosure blank (100 x 65 x 30 mm) driven by constraints
    let f1 = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "xy",
            "points": [[-48.0, -31.0], [49.0, -33.0], [51.0, 32.0], [-49.0, 33.5]],
            "below": 15.0,
            "above": 15.0,
            "name": "Enclosure Blank"
        }),
    )["id"]
        .as_str()
        .expect("f1 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.set_constraints",
        json!({
            "id": f1,
            "constraints": rect_constraints_centered(100.0, 65.0),
        }),
    );

    // f2: Hollowed enclosure housing (2.5 mm wall and floor, open on top)
    call_strict(
        &registry,
        &mut session,
        cadio_model::commands::SHELL,
        json!({
            "id": f1,
            "wall": 2.5,
            "open": "top"
        }),
    );

    // f3: Corner-filleted enclosure lid (100 x 65 x 3.0 mm, R4 corners), placed as f4
    let f3 = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "xy",
            "points": [[-48.0, -31.0], [49.0, -33.0], [51.0, 32.0], [-49.0, 33.5]],
            "below": 1.5,
            "above": 1.5,
            "name": "Enclosure Lid"
        }),
    )["id"]
        .as_str()
        .expect("f3 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.set_constraints",
        json!({
            "id": f3,
            "constraints": rect_constraints_centered(100.0, 65.0),
        }),
    );

    call_strict(
        &registry,
        &mut session,
        cadio_model::commands::FILLET,
        json!({
            "id": f3,
            "radius": 4.0
        }),
    );

    call_strict(
        &registry,
        &mut session,
        "doc.set_hidden",
        json!({ "id": f3, "hidden": true }),
    );

    call_strict(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({
            "definition": f3,
            "x": 0.0,
            "y": 0.0,
            "z": 16.5,
            "spin": 0.0,
            "tilt": 0.0,
            "roll": 0.0,
            "quantity": 1
        }),
    );

    // f5: Internal PCB M3 standoff boss (8 x 8 x 6 mm with Ø3.2 mm bore), placed 4x on 80 x 45 mm pattern
    let f5 = call_strict(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({
            "width": 8.0,
            "height": 8.0,
            "below": 3.0,
            "above": 3.0,
            "name": "PCB Standoff M3"
        }),
    )["id"]
        .as_str()
        .expect("f5 id")
        .to_owned();

    call_strict(
        &registry,
        &mut session,
        "doc.cut_hole",
        json!({
            "id": f5,
            "radius": 1.6
        }),
    );

    call_strict(
        &registry,
        &mut session,
        "doc.set_hidden",
        json!({ "id": f5, "hidden": true }),
    );

    for (x, y) in [(40.0, 22.5), (-40.0, 22.5), (-40.0, -22.5), (40.0, -22.5)] {
        call_strict(
            &registry,
            &mut session,
            "doc.occurrence",
            json!({
                "definition": f5,
                "x": x,
                "y": y,
                "z": -9.5,
                "spin": 0.0,
                "tilt": 0.0,
                "roll": 0.0,
                "quantity": 1
            }),
        );
    }

    save_session_via_doc_save(&registry, &mut session, dir, "enclosure_shell.cadio")
}

fn feature_body(session: &Session, id: &str) -> cadio_model::Body {
    session
        .features()
        .iter()
        .find(|feature| feature.id == id)
        .and_then(|feature| feature.body.as_ref())
        .map(|body| body.as_ref().clone())
        .unwrap_or_else(|| panic!("feature `{id}` states no body"))
}

/// A closed, valid solid: the kernel accepts its topology and its mesh closes.
fn assert_closed_solid(session: &Session, id: &str, tag: &str) -> cadio_model::Body {
    let body = feature_body(session, id);
    cadio_kernel::validate::validate(&body)
        .unwrap_or_else(|error| panic!("{tag}: `{id}` is not a valid B-Rep: {error:?}"));
    let mesh = cadio_kernel::tessellate(&body, cadio_model::Tolerance::default())
        .unwrap_or_else(|error| panic!("{tag}: `{id}` does not tessellate: {error}"));
    assert!(
        cadio_kernel::is_closed(&mesh),
        "{tag}: `{id}` mesh must be a closed manifold"
    );
    let volume = cadio_kernel::mass::volume(&body);
    assert!(
        volume > 0.0,
        "{tag}: `{id}` volume must be positive, got {volume}"
    );
    body
}

fn verify_step_and_stl_exports(
    session: &mut Session,
    registry: &Registry,
    export_dir: &Path,
    tag: &str,
    feature_ids: &[&str],
) {
    let mut session_for_export = session.clone_document();
    session_for_export.set_recording(false);

    for feature_id in feature_ids {
        let step_path = export_dir.join(format!("{tag}_{feature_id}.step"));
        let step_res = call_strict(
            registry,
            &mut session_for_export,
            "doc.export_step",
            json!({
                "id": feature_id,
                "path": step_path.to_string_lossy()
            }),
        );
        let step_faces = step_res["faces"].as_u64().expect("step faces") as usize;
        assert!(step_faces > 0, "{tag} {feature_id} step faces > 0");
        let step_text = std::fs::read_to_string(&step_path).expect("read exported STEP");
        assert!(
            step_text.starts_with("ISO-10303-21;"),
            "{tag} {feature_id} STEP must start with ISO-10303-21;"
        );
        assert!(
            step_text.contains("MANIFOLD_SOLID_BREP"),
            "{tag} {feature_id} STEP must contain MANIFOLD_SOLID_BREP"
        );
        let (roundtrip_body, roundtrip_unit) =
            cadio_exchange::read_step(&step_path).expect("STEP round-trip must succeed");
        assert_eq!(roundtrip_unit, cadio_model::Unit::Millimetre);
        assert_eq!(roundtrip_body.face_count(), step_faces);
        let original_vol = session_for_export
            .features()
            .iter()
            .find(|f| f.id == *feature_id)
            .and_then(|f| f.volume())
            .expect("feature volume");
        let roundtrip_vol = cadio_kernel::mass::volume(&roundtrip_body);
        assert!(
            (roundtrip_vol - original_vol).abs() < 1e-2,
            "{tag} {feature_id} STEP round-trip volume mismatch: {roundtrip_vol} vs {original_vol}"
        );

        // ASCII STL export + parse + closed-mesh check
        let stl_ascii_path = export_dir.join(format!("{tag}_{feature_id}_ascii.stl"));
        let stl_ascii_res = call_strict(
            registry,
            &mut session_for_export,
            "doc.export_stl",
            json!({
                "id": feature_id,
                "path": stl_ascii_path.to_string_lossy(),
                "binary": false
            }),
        );
        assert_eq!(stl_ascii_res["format"], json!("ascii"));
        let ascii_triangles_count =
            stl_ascii_res["triangles"].as_u64().expect("triangles") as usize;
        assert!(ascii_triangles_count > 0);
        let ascii_text = std::fs::read_to_string(&stl_ascii_path).expect("read ASCII STL");
        let ascii_tris = cadio_exchange::read_ascii(&ascii_text).expect("parse ASCII STL");
        assert_eq!(ascii_tris.len(), ascii_triangles_count);
        assert!(
            cadio_kernel::is_closed(&ascii_tris),
            "{tag} {feature_id} ASCII STL mesh must be closed"
        );

        // Binary STL export + parse + closed-mesh check
        let stl_bin_path = export_dir.join(format!("{tag}_{feature_id}_bin.stl"));
        let stl_bin_res = call_strict(
            registry,
            &mut session_for_export,
            "doc.export_stl",
            json!({
                "id": feature_id,
                "path": stl_bin_path.to_string_lossy(),
                "binary": true
            }),
        );
        assert_eq!(stl_bin_res["format"], json!("binary"));
        let bin_triangles_count = stl_bin_res["triangles"].as_u64().expect("triangles") as usize;
        assert_eq!(bin_triangles_count, ascii_triangles_count);
        let bin_bytes = std::fs::read(&stl_bin_path).expect("read binary STL");
        let (bin_tris, bin_unit) =
            cadio_exchange::read_binary(&stl_bin_path).expect("parse binary STL");
        assert_eq!(bin_unit, "mm");
        assert_eq!(bin_tris.len(), bin_triangles_count);
        assert_eq!(bin_bytes.len(), 84 + 50 * bin_triangles_count);
        assert!(
            cadio_kernel::is_closed(&bin_tris),
            "{tag} {feature_id} binary STL mesh must be closed"
        );

        println!(
            "EXPORT {tag}.{feature_id}: step_faces={step_faces}, step_bytes={}, stl_triangles={ascii_triangles_count}, stl_ascii_bytes={}, stl_bin_bytes={}",
            step_text.len(),
            ascii_text.len(),
            bin_bytes.len()
        );
    }
}

fn verify_benchmark_end_to_end(
    name: &str,
    canonical_builder: fn(&Path) -> String,
    export_feature_ids: &[&str],
    assert_base_outcomes: fn(&Value, &Value),
    edit_plan: Value,
    assert_edit_outcomes: fn(&Value, &Session),
) {
    let dir = TempDir::new(name);
    let data_home = dir.path().join("data");
    std::fs::create_dir_all(&data_home).expect("data dir");

    let expected_text = canonical_builder(dir.path());
    let path = benchmark_path(name);
    let committed_text = std::fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!("missing benchmark file {}: {err}", path.display());
    });
    assert_eq!(
        committed_text,
        expected_text,
        "{} must match real Cadio Session + doc.save canonical output",
        path.display()
    );

    let parsed = Document::parse(&committed_text).expect("parse benchmark .cadio");
    let expected_base_digest = parsed.digest().to_string();

    // 1. Standalone `cadio run <benchmark>.cadio` (twice to confirm determinism)
    let first_run = run_cadio_cli(
        dir.path(),
        &data_home,
        &["run", path.to_str().expect("utf8 path")],
    );
    assert_eq!(
        first_run.status.code(),
        Some(0),
        "cadio run {name} failed: stderr={}",
        String::from_utf8_lossy(&first_run.stderr)
    );
    let first_report = parse_stdout_json(&first_run);
    assert_eq!(first_report["ok"], json!(true), "{first_report}");
    assert_eq!(first_report["rolled_back"], json!(false));
    assert!(first_report.get("patch").is_none());

    let second_run = run_cadio_cli(
        dir.path(),
        &data_home,
        &["run", path.to_str().expect("utf8 path")],
    );
    assert_eq!(second_run.status.code(), Some(0));
    let second_report = parse_stdout_json(&second_run);
    assert_eq!(
        first_report["document"], second_report["document"],
        "{name}: cadio run must be deterministic"
    );

    let registry = strict_registry();
    let mut replayed = program::replay(&registry, &parsed).expect("program::replay succeeds");
    let report = call_strict(&registry, &mut replayed, "observe.report", json!({}));
    let bodies = report["bodies"].as_u64().expect("bodies");
    let faces = report["faces"].as_u64().expect("faces");
    let edges = report["edges"].as_u64().expect("edges");
    let volume = report["volume"].as_f64().expect("volume");
    let area = report["area"].as_f64().expect("area");
    assert!(bodies >= 1, "{name}: bodies >= 1");
    assert!(faces > 0, "{name}: faces > 0");
    assert!(edges > 0, "{name}: edges > 0");
    assert!(volume > 0.0, "{name}: volume > 0");
    assert!(area > 0.0, "{name}: area > 0");

    let bom = call_strict(&registry, &mut replayed, "observe.bom", json!({}));
    let visible_vol: f64 = replayed
        .features()
        .iter()
        .filter(|f| !f.suppressed && !f.hidden)
        .filter_map(|f| f.volume())
        .sum();
    let active_vol: f64 = replayed
        .features()
        .iter()
        .filter(|f| !f.suppressed)
        .filter_map(|f| f.volume())
        .sum();
    println!(
        "BENCHMARK {name}: digest={expected_base_digest}, bodies={bodies}, faces={faces}, edges={edges}, report_volume={volume:.4}, active_volume={active_vol:.4}, visible_volume={visible_vol:.4}, area={area:.4}, bom={bom}"
    );
    for feature in replayed.features() {
        println!(
            "  FEATURE {name}.{}: name={:?}, suppressed={}, hidden={}, faces={:?}, edges={:?}, volume={:.4}, area={:.4}, constraints={}",
            feature.id,
            feature.name,
            feature.suppressed,
            feature.hidden,
            feature.face_count(),
            feature.edge_count(),
            feature.volume().unwrap_or(0.0),
            feature.area().unwrap_or(0.0),
            feature.sketch_constraints.len()
        );
    }
    assert_base_outcomes(&first_report, &bom);

    // 2. Real STEP and STL exports on primary benchmark solids
    verify_step_and_stl_exports(
        &mut replayed,
        &registry,
        dir.path(),
        name,
        export_feature_ids,
    );

    // 3. Parametric edit plan via `cadio run <edit_plan.json> --base <benchmark>.cadio`
    let edit_plan_path = dir.path().join(format!("{name}_edit_plan.json"));
    std::fs::write(
        &edit_plan_path,
        serde_json::to_string_pretty(&edit_plan).expect("serialize edit plan"),
    )
    .expect("write edit plan");

    let base_out = run_cadio_cli(
        dir.path(),
        &data_home,
        &[
            "run",
            edit_plan_path.to_str().expect("utf8 plan path"),
            "--base",
            path.to_str().expect("utf8 benchmark path"),
        ],
    );
    assert_eq!(
        base_out.status.code(),
        Some(0),
        "cadio run --base {name} failed: stderr={}",
        String::from_utf8_lossy(&base_out.stderr)
    );
    let edit_report = parse_stdout_json(&base_out);
    assert_eq!(edit_report["ok"], json!(true), "{edit_report}");
    assert_eq!(edit_report["rolled_back"], json!(false));
    assert_eq!(edit_report["diff"]["unchanged"], json!(false));

    let patch = &edit_report["patch"];
    assert_eq!(patch["base_digest"], json!(expected_base_digest), "{patch}");
    assert_eq!(patch["valid"], json!(true), "{patch}");
    assert_eq!(patch["drift"], json!([]), "{patch}");
    assert!(
        patch["changes"]
            .as_array()
            .is_some_and(|changes| !changes.is_empty()),
        "{name}: patch must contain changes: {patch}"
    );

    let patch_text = patch["text"].as_str().expect("patch text");
    assert_eq!(
        Document::parse(patch_text)
            .expect("canonical patch text parses")
            .to_text(),
        patch_text
    );

    let patch_file = dir.path().join(format!("{name}_patch.cadio"));
    std::fs::write(&patch_file, patch_text).expect("write patch file");

    let mut target_session = Session::new();
    program::with_data_dir(&data_home, || {
        call_strict(
            &registry,
            &mut target_session,
            "doc.open",
            json!({ "path": path.to_str().expect("utf8 benchmark path") }),
        );
        let review = call_strict(
            &registry,
            &mut target_session,
            "doc.patch",
            json!({ "path": patch_file.to_str().expect("utf8 patch path") }),
        );
        assert_eq!(review["base_digest"], json!(expected_base_digest));
        assert_eq!(review["drift"], json!([]));
        assert_eq!(review["changes"], patch["changes"]);

        call_strict(
            &registry,
            &mut target_session,
            "doc.apply_patch",
            json!({
                "path": patch_file.to_str().expect("utf8 patch path"),
                "discard": true
            }),
        );
    });

    assert_edit_outcomes(&edit_report, &target_session);
}

#[test]
fn nema17_bracket_benchmark_runs_exports_and_patches() {
    let edit_plan = json!({
        "steps": [
            {
                "id": "doc.set_constraints",
                "params": {
                    "id": "f1",
                    "constraints": nema17_bracket_constraints(55.0)
                }
            }
        ]
    });

    fn check_edit(edit_report: &Value, patched: &Session) {
        let changed = edit_report["diff"]["changed"]
            .as_array()
            .expect("changed array");
        assert!(
            changed
                .iter()
                .any(|row| row["id"] == json!("f1") && row["parameter"] == json!("constraints")),
            "expected f1 constraints diff: {edit_report}"
        );

        let expected_f1_vol = {
            let radius = 1.5_f64;
            let corner_delta = radius * radius * (1.0 - std::f64::consts::FRAC_PI_4);
            let l_area = 55.0 * 6.0 + 42.3 * 6.0 - 5.0 * corner_delta;
            l_area * 42.3
        };
        let patched_f1_vol = patched.features()[0].volume().expect("patched f1 volume");
        let run_f1_vol = edit_report["document"]["features"][0]["volume"]
            .as_f64()
            .expect("run f1 volume");
        assert!(
            (patched_f1_vol - expected_f1_vol).abs() < 1e-2,
            "expected {expected_f1_vol}, got {patched_f1_vol}"
        );
        assert!(
            (run_f1_vol - expected_f1_vol).abs() < 1e-2,
            "expected {expected_f1_vol}, got {run_f1_vol}"
        );
    }

    fn check_base(run_report: &Value, bom: &Value) {
        let features = run_report["document"]["features"]
            .as_array()
            .expect("features");
        assert_eq!(features.len(), 7);
        assert_eq!(
            features[0]["constraints"].as_array().map(Vec::len),
            Some(11)
        );
        let expected_f1_vol = {
            let r = 1.5_f64;
            let corner_delta = r * r * (1.0 - std::f64::consts::FRAC_PI_4);
            (42.3 * 6.0 + 42.3 * 6.0 - 5.0 * corner_delta) * 42.3
        };
        let f1_vol = features[0]["volume"].as_f64().expect("f1 volume");
        assert!((f1_vol - expected_f1_vol).abs() < 1e-2, "{f1_vol}");
        let expected_f2_vol = (42.3 * 42.3 - std::f64::consts::PI * 11.0 * 11.0) * 5.0;
        let f2_vol = features[1]["volume"].as_f64().expect("f2 volume");
        assert!((f2_vol - expected_f2_vol).abs() < 1e-2, "{f2_vol}");
        let bom_rows = bom.as_array().expect("bom rows");
        assert_eq!(bom_rows.len(), 1);
        assert_eq!(bom_rows[0]["definition"], json!("f3"));
        assert_eq!(bom_rows[0]["quantity"], json!(4));
    }

    verify_benchmark_end_to_end(
        "nema17_bracket",
        build_nema17_bracket_document,
        &["f1", "f2"],
        check_base,
        edit_plan,
        check_edit,
    );
}

#[test]
fn flanged_coupling_benchmark_runs_exports_and_patches() {
    let edit_plan = json!({
        "steps": [
            {
                "id": "doc.set_params",
                "params": {
                    "id": "f1",
                    "params": {
                        "outer": 36.0,
                        "top": 32.0
                    }
                }
            }
        ]
    });

    fn check_base(run_report: &Value, bom: &Value) {
        let features = run_report["document"]["features"]
            .as_array()
            .expect("features");
        assert_eq!(features.len(), 10);
        let expected_f1_vol = std::f64::consts::PI
            * 10.0
            * ((32.0_f64 * 32.0 + 32.0 * 28.0 + 28.0 * 28.0) / 3.0 - 10.0 * 10.0);
        let f1_vol = features[0]["volume"].as_f64().expect("f1 volume");
        assert!((f1_vol - expected_f1_vol).abs() < 1e-2, "{f1_vol}");
        let expected_f2_vol = std::f64::consts::PI * (18.0_f64 * 18.0 - 10.0 * 10.0) * 20.0;
        let f2_vol = features[1]["volume"].as_f64().expect("f2 volume");
        assert!((f2_vol - expected_f2_vol).abs() < 1e-2, "{f2_vol}");
        let bom_rows = bom.as_array().expect("bom rows");
        assert_eq!(bom_rows.len(), 2);
        assert_eq!(bom_rows[0]["definition"], json!("f3"));
        assert_eq!(bom_rows[0]["quantity"], json!(1));
        assert_eq!(bom_rows[1]["definition"], json!("f5"));
        assert_eq!(bom_rows[1]["quantity"], json!(4));
    }

    fn check_edit(edit_report: &Value, patched: &Session) {
        let changed = edit_report["diff"]["changed"]
            .as_array()
            .expect("changed array");
        assert!(
            changed.iter().any(|row| {
                row["id"] == json!("f1")
                    && row["command"] == json!("doc.revolve")
                    && row["parameter"] == json!("outer")
                    && row["before"] == json!(32.0)
                    && row["after"] == json!(36.0)
            }),
            "expected outer radius change in diff: {edit_report}"
        );
        assert!(
            changed.iter().any(|row| {
                row["id"] == json!("f1")
                    && row["command"] == json!("doc.revolve")
                    && row["parameter"] == json!("top")
                    && row["before"] == json!(28.0)
                    && row["after"] == json!(32.0)
            }),
            "expected top radius change in diff: {edit_report}"
        );

        let expected_f1_vol = std::f64::consts::PI
            * 10.0
            * ((36.0_f64 * 36.0 + 36.0 * 32.0 + 32.0 * 32.0) / 3.0 - 10.0 * 10.0);
        let patched_f1_vol = patched.features()[0].volume().expect("patched f1 volume");
        let run_f1_vol = edit_report["document"]["features"][0]["volume"]
            .as_f64()
            .expect("run f1 volume");
        assert!(
            (patched_f1_vol - expected_f1_vol).abs() < 1e-2,
            "expected {expected_f1_vol}, got {patched_f1_vol}"
        );
        assert!(
            (run_f1_vol - expected_f1_vol).abs() < 1e-2,
            "expected {expected_f1_vol}, got {run_f1_vol}"
        );
    }

    verify_benchmark_end_to_end(
        "flanged_coupling",
        build_flanged_coupling_document,
        &["f1", "f2"],
        check_base,
        edit_plan,
        check_edit,
    );
}

#[test]
fn enclosure_shell_benchmark_runs_exports_and_patches() {
    let edit_plan = json!({
        "steps": [
            {
                "id": "doc.set_constraints",
                "params": {
                    "id": "f1",
                    "constraints": rect_constraints_centered(110.0, 70.0)
                }
            },
            {
                "id": "doc.set_suppressed",
                "params": {
                    "id": "f2",
                    "suppressed": true
                }
            },
            {
                "id": "doc.shell",
                "params": {
                    "id": "f1",
                    "wall": 3.0,
                    "open": "top"
                }
            },
            {
                "id": "doc.set_constraints",
                "params": {
                    "id": "f3",
                    "constraints": rect_constraints_centered(110.0, 70.0)
                }
            }
        ]
    });

    fn check_base(run_report: &Value, bom: &Value) {
        let features = run_report["document"]["features"]
            .as_array()
            .expect("features");
        assert_eq!(features.len(), 9);
        assert_eq!(features[0]["suppressed"], json!(true));
        let f2_vol = features[1]["volume"].as_f64().expect("f2 shell volume");
        assert!((f2_vol - 38250.0).abs() < 1e-2, "{f2_vol}");
        let expected_lid_vol =
            (100.0 * 65.0 - 4.0 * 16.0 * (1.0 - std::f64::consts::FRAC_PI_4)) * 3.0;
        let f4_vol = features[3]["volume"].as_f64().expect("f4 lid volume");
        assert!((f4_vol - expected_lid_vol).abs() < 1e-2, "{f4_vol}");
        let bom_rows = bom.as_array().expect("bom rows");
        assert_eq!(bom_rows.len(), 2);
        assert_eq!(bom_rows[0]["definition"], json!("f3"));
        assert_eq!(bom_rows[0]["quantity"], json!(1));
        assert_eq!(bom_rows[1]["definition"], json!("f5"));
        assert_eq!(bom_rows[1]["quantity"], json!(4));
    }

    fn check_edit(edit_report: &Value, patched: &Session) {
        assert_eq!(edit_report["diff"]["added"], json!(["f10"]));
        let changed = edit_report["diff"]["changed"]
            .as_array()
            .expect("changed array");
        assert!(
            changed.iter().any(|row| {
                row["id"] == json!("f2")
                    && row["parameter"] == json!("suppressed")
                    && row["before"] == json!(false)
                    && row["after"] == json!(true)
            }),
            "expected f2 suppressed diff: {edit_report}"
        );
        assert!(
            changed
                .iter()
                .any(|row| row["id"] == json!("f3") && row["parameter"] == json!("constraints")),
            "expected f3 constraints diff: {edit_report}"
        );

        let expected_shell_vol = 110.0 * 70.0 * 30.0 - 104.0 * 64.0 * 27.0;
        let f10 = patched
            .features()
            .iter()
            .find(|f| f.id == "f10")
            .expect("f10 in patched session");
        let patched_shell_vol = f10.volume().expect("f10 volume");
        assert!(
            (patched_shell_vol - expected_shell_vol).abs() < 1e-2,
            "expected {expected_shell_vol}, got {patched_shell_vol}"
        );

        let expected_lid_vol =
            (110.0 * 70.0 - 4.0 * 16.0 * (1.0 - std::f64::consts::FRAC_PI_4)) * 3.0;
        let f4 = patched
            .features()
            .iter()
            .find(|f| f.id == "f4")
            .expect("f4 lid occurrence in patched session");
        let patched_lid_vol = f4.volume().expect("f4 lid occurrence refreshed volume");
        assert!(
            (patched_lid_vol - expected_lid_vol).abs() < 1e-2,
            "expected lid {expected_lid_vol}, got {patched_lid_vol}"
        );
    }

    verify_benchmark_end_to_end(
        "enclosure_shell",
        build_enclosure_shell_document,
        &["f2", "f3", "f5"],
        check_base,
        edit_plan,
        check_edit,
    );
}

// -------------------------------------------------------------------------------------------------
// Stage 1 graduation benchmarks: one end-to-end part or assembly per Stage 1 closure.
// -------------------------------------------------------------------------------------------------

/// Stage 1 exchange closure: a bored plate writes a STEP AP214 file and reads back as the same
/// solid, and imports into a fresh document as that solid again.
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

fn plane_to_screen(
    view: &gpui_kit::Entity<Shell>,
    cx: &mut gpui_kit::VisualTestContext,
    u: f64,
    v: f64,
) -> (f32, f32) {
    let handle = cx
        .update(|_, cx| handles::snapshot(cx))
        .into_iter()
        .find(|handle: &HandleInfo| handle.name == "sketch:add" || handle.name == "viewport")
        .expect("a sketch or viewport handle");
    let viewport = cadio_viewer::Viewport::new(handle.width, handle.height);
    cx.update(|_, cx| {
        let camera = *view.read(cx).session().view().camera();
        let screen = camera
            .project(cadio_viewer::Vec3::new(u as f32, v as f32, 0.0), viewport)
            .unwrap_or_else(|| panic!("({u}, {v}) is not on screen"))
            .screen;
        (screen.x, screen.y)
    })
}

/// Stage 1 sketching closure: extend, fillet, chamfer, the live snap cue and constraint state,
/// then a closed loop extruded into a valid solid of positive volume.
#[gpui_kit::test]
fn stage1_sketch_closure_to_solid_benchmark(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;

    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::new(window, cx)
    });
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    let call = |cx: &mut gpui_kit::VisualTestContext, id: &str, params: Value| -> Value {
        let out = cx.update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell
                    .call(id, params, cx)
                    .map(|outcome| outcome.result)
                    .unwrap_or_else(|error| panic!("`{id}` refused: {error}"))
            })
        });
        cx.update(|window, cx| window.render_frame(cx));
        out
    };

    // 1. An open segment extended onto a construction line, and its plain refusal afterwards.
    call(cx, "sketch.begin", json!({ "plane": "xy" }));
    for [x, y] in [[0.0, 0.0], [4.0, 0.0]] {
        call(
            cx,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        );
    }
    call(cx, "sketch.construction", json!({ "enabled": true }));
    for [x, y] in [[8.0, -2.0], [8.0, 2.0]] {
        call(
            cx,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        );
    }
    call(cx, "sketch.construction", json!({ "enabled": false }));
    let extended = call(cx, "sketch.extend", json!({ "segment": 0 }));
    assert_eq!(extended["segment"], json!(0));
    assert_eq!(extended["to"], json!([8.0, 0.0]));
    let end = cx
        .update(|_, cx| view.read(cx).sketch_point_at(1))
        .expect("the extended end");
    assert!(
        (end.x - 8.0).abs() < 1e-6 && end.y.abs() < 1e-6,
        "the end moved onto the construction line: {end:?}"
    );
    let refused = cx
        .update(|_, cx| {
            view.update(cx, |shell, cx| {
                shell
                    .call("sketch.extend", json!({ "segment": 0 }), cx)
                    .err()
                    .map(|error| error.to_string())
            })
        })
        .expect("there is nothing further ahead");
    assert!(
        refused.contains("cannot be extended"),
        "the refusal names the condition: {refused}"
    );
    call(cx, "sketch.cancel", json!({}));

    // 2. The live inference cue reads as one word while hovering level with the previous point.
    call(cx, "sketch.begin", json!({ "plane": "xy" }));
    for [x, y] in [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [0.0, 2.0]] {
        call(
            cx,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        );
    }
    call(cx, "view.zoom", json!({ "factor": 4.0 }));
    let (hx, hy) = plane_to_screen(&view, cx, 2.0, 2.02);
    let canvas = cx
        .update(|_, cx| handles::snapshot(cx))
        .into_iter()
        .find(|handle| handle.name == "sketch:add")
        .expect("the sketch canvas handle");
    let at = gpui_kit::point(gpui_kit::px(canvas.x + hx), gpui_kit::px(canvas.y + hy));
    cx.simulate_mouse_move(at, None, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_snap_preview()),
        Some("horizontal"),
        "the live cue reads the horizontal inference"
    );
    let dof_before = cx
        .update(|_, cx| view.read(cx).sketch_dof())
        .expect("an active sketch states its DOF");
    assert!(dof_before > 0, "a free outline has freedom left");
    let state = cx
        .update(|_, cx| view.read(cx).sketch_constraint_state())
        .expect("an active sketch states its constraint state");
    assert_eq!(state, "under_constrained");
    call(
        cx,
        "sketch.constrain",
        json!({ "kind": "horizontal", "segment": 0 }),
    );
    let dof_after = cx
        .update(|_, cx| view.read(cx).sketch_dof())
        .expect("an active sketch states its DOF");
    assert!(
        dof_after < dof_before,
        "the constraint removes freedom: {dof_before} -> {dof_after}"
    );
    call(cx, "sketch.cancel", json!({}));

    // 3. A rectangle's corner fillet becomes one tangent arc and drops the stale constraint.
    call(cx, "sketch.begin", json!({ "plane": "xy" }));
    call(cx, "sketch.tool", json!({ "tool": "center_rect" }));
    for [x, y] in [[0.0, 0.0], [2.0, 1.0]] {
        call(
            cx,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        );
    }
    call(
        cx,
        "sketch.constrain",
        json!({ "kind": "horizontal", "segment": 0 }),
    );
    let fillet = call(
        cx,
        "sketch.fillet",
        json!({ "segment": 0, "other_segment": 1, "radius": 0.5 }),
    );
    assert_eq!(fillet["radius"], json!(0.5));
    assert!((fillet["tangent_length"].as_f64().unwrap() - 0.5).abs() < 1e-6);
    assert_eq!(cx.update(|_, cx| view.read(cx).sketch_arcs()), 1);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_constraints_count()),
        0,
        "the corner edit drops the constraint naming the renumbered segment"
    );
    call(cx, "sketch.cancel", json!({}));

    // 4. A rectangle with one bevelled corner closes into a solid of the exact area it keeps.
    call(cx, "sketch.begin", json!({ "plane": "xy" }));
    call(cx, "sketch.tool", json!({ "tool": "center_rect" }));
    for [x, y] in [[0.0, 0.0], [2.0, 1.0]] {
        call(
            cx,
            "sketch.input",
            json!({ "value": format!("{x}, {y}"), "commit": true }),
        );
    }
    let rectangle: Vec<cadio_model::Point2> = (0..cx.update(|_, cx| view.read(cx).sketch_points()))
        .filter_map(|index| cx.update(|_, cx| view.read(cx).sketch_point_at(index)))
        .collect();
    assert_eq!(rectangle.len(), 4, "a rectangle is four corners");
    let rectangle_area = 0.5
        * (0..rectangle.len())
            .map(|index| {
                let a = rectangle[index];
                let b = rectangle[(index + 1) % rectangle.len()];
                a.x * b.y - b.x * a.y
            })
            .sum::<f64>()
            .abs();
    assert!(rectangle_area > 0.0, "the outline has an area");

    let chamfer = call(
        cx,
        "sketch.chamfer",
        json!({ "segment": 0, "other_segment": 1, "distance1": 0.5, "distance2": 0.25 }),
    );
    assert_eq!(chamfer["distance1"], json!(0.5));
    assert_eq!(chamfer["distance2"], json!(0.25));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).sketch_arcs()),
        0,
        "a chamfer is a straight bevel"
    );
    call(cx, "sketch.set_depth", json!({ "depth": 10.0 }));
    let created = call(cx, "sketch.close", json!({}));
    let id = created["id"]
        .as_str()
        .expect("the closed outline's body")
        .to_owned();
    assert!(
        cx.update(|_, cx| view.read(cx).sketch_snap_preview())
            .is_none(),
        "the preview clears with the sketch"
    );

    let registry = strict_registry();
    let document = cx.update(|_, cx| program::save(view.read(cx).session()));
    let replayed = program::replay(&registry, &document).expect("the outline replays");
    assert!(
        replayed.features().iter().any(|feature| feature.id == id),
        "the closed outline replays to its own body: {id}"
    );
    let body = assert_closed_solid(&replayed, &id, "stage1-sketch");
    // The bevel is a right triangle of legs 0.5 and 0.25 cut out of the rectangle.
    let expected_area = rectangle_area - 0.5 * 0.5 * 0.25;
    let volume = cadio_kernel::mass::volume(&body);
    assert!(
        (volume - expected_area * 10.0).abs() < 0.05,
        "the bevelled rect extrudes to {} mm3, got {volume}",
        expected_area * 10.0
    );

    println!(
        "BENCHMARK stage1_sketch_closure_to_solid: dof={dof_before}->{dof_after}, state={state}, arcs=0, volume={volume:.4}, expected={:.4}",
        expected_area * 10.0
    );
}
