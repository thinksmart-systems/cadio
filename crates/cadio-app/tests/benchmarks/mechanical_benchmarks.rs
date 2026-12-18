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

use builders::{nema17_bracket_constraints, rect_constraints_centered};
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use cadio_app::session::HandleInfo;
use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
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
            json!({"path":patch_file,"base_digest":review["base_digest"],"expected_digest":review["digest"]}),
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
            {"id": "doc.set_parameter", "params":{"name":"wall","expr":"3"}},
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
        assert_eq!(features.len(), 14);
        assert_eq!(features[1]["placement"]["x"], 0.);
        assert_eq!(features[0]["suppressed"], json!(true));
        let f2_vol = features[1]["volume"].as_f64().expect("f2 shell volume");
        assert!((f2_vol - 38250.0).abs() < 1e-2, "{f2_vol}");
        let expected_lid_vol =
            (100.0 * 65.0 - 4.0 * 16.0 * (1.0 - std::f64::consts::FRAC_PI_4)) * 3.0;
        let f5_vol = features[4]["volume"].as_f64().expect("f5 lid volume");
        assert!((f5_vol - expected_lid_vol).abs() < 1e-2, "{f5_vol}");
        let bom_rows = bom.as_array().expect("bom rows");
        assert_eq!(bom_rows.len(), 2);
        assert_eq!(bom_rows[0]["definition"], json!("f3"));
        assert_eq!(bom_rows[0]["quantity"], json!(1));
        assert_eq!(bom_rows[1]["definition"], json!("f4"));
        assert_eq!(bom_rows[1]["quantity"], json!(4));
    }

    fn check_edit(edit_report: &Value, patched: &Session) {
        assert_eq!(edit_report["diff"]["added"], json!([]));
        assert!(
            patched.features()[5..9]
                .iter()
                .all(|post| post.placement.z == -9.)
        );
        let expected_shell_vol = 110.0 * 70.0 * 30.0 - 104.0 * 64.0 * 27.0;
        let shell = &patched.features()[1];
        assert_eq!(shell.id, "f2");
        assert!(!shell.suppressed);
        let patched_shell_vol = shell.volume().expect("shell volume");
        assert!(
            (patched_shell_vol - expected_shell_vol).abs() < 1e-2,
            "expected {expected_shell_vol}, got {patched_shell_vol}"
        );

        let expected_lid_vol =
            (110.0 * 70.0 - 4.0 * 16.0 * (1.0 - std::f64::consts::FRAC_PI_4)) * 3.0;
        let f5 = patched
            .features()
            .iter()
            .find(|f| f.id == "f5")
            .expect("f5 lid occurrence in patched session");
        let patched_lid_vol = f5.volume().expect("f5 lid occurrence refreshed volume");
        assert!(
            (patched_lid_vol - expected_lid_vol).abs() < 1e-2,
            "expected lid {expected_lid_vol}, got {patched_lid_vol}"
        );
    }

    verify_benchmark_end_to_end(
        "enclosure_shell",
        build_enclosure_shell_document,
        &["f2", "f3", "f4"],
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
use builders::{
    build_enclosure_shell_document, build_flanged_coupling_document, build_nema17_bracket_document,
};

mod builders;
#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
mod sketch_closure;
mod stage1;
