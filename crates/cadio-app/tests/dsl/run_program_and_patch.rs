//! Public-interface TDD tests for `deliver-document-program` 6.2:
//! running standalone `.cadio` document programs via `plan::run_program` / `cadio run <doc.cadio>`
//! and running plans against a saved base document via `plan::run_against_document` /
//! `cadio run <plan.json> --base <doc.cadio>` with identity-level `diff` and canonical `patch`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use cadio_app::session::plan::{self, Plan, PlanReport};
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
            "cadio-run-program-{tag}-{}-{nanos}",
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

fn build_saved_box_document() -> String {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    registry
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 30.0, "below": 2.5, "above": 2.5 }),
            &mut session,
            &ui,
        )
        .expect("create base box");
    program::save(&session).to_text()
}

fn build_saved_constrained_profile_document() -> String {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    let profile = registry
        .call(
            cadio_model::commands::CREATE_PROFILE,
            json!({
                "plane": "xy",
                "points": [[0.0, 0.0], [35.0, 2.0], [37.0, 18.0], [-2.0, 16.0]],
                "below": 5.0,
                "above": 5.0,
            }),
            &mut session,
            &ui,
        )
        .expect("create skewed profile");
    let id = profile.result["id"].as_str().expect("id").to_owned();
    let constraints = json!([
        {"kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0},
        {"kind": "horizontal", "segment": 0},
        {"kind": "vertical", "segment": 1},
        {"kind": "horizontal", "segment": 2},
        {"kind": "vertical", "segment": 3},
        {"kind": "distance", "a": 0, "b": 1, "value": 40.0},
        {"kind": "distance", "a": 1, "b": 2, "value": 20.0},
    ]);
    registry
        .call(
            "doc.set_constraints",
            json!({ "id": id, "constraints": constraints }),
            &mut session,
            &ui,
        )
        .expect("attach constraints");
    program::save(&session).to_text()
}

#[test]
fn run_program_refuses_unsupported_version_unknown_command_and_identity_mismatch() {
    // 1. Unsupported format version (# cadio-document 999)
    let unsupported = "# cadio-document 999\n! id bad\n! name Bad\n! units mm\n";
    let version_report: PlanReport = plan::run_program(unsupported, Default::default());
    assert!(!version_report.ok);
    assert_eq!(version_report.failed_at, Some(0));
    assert!(!version_report.rolled_back);
    assert!(version_report.diff.is_none());
    assert!(version_report.patch.is_none());
    let err = version_report.steps[0]
        .error
        .as_ref()
        .expect("structured error");
    assert_eq!(err["kind"], json!("unsupported_schema"));
    assert!(
        err["message"].as_str().unwrap_or_default().contains("999"),
        "error should name declared version 999: {err}"
    );

    // 2. Unknown command
    let unknown_cmd = concat!(
        "# cadio-document 2\n",
        "! id test\n",
        "! name Test\n",
        "! units mm\n",
        "+ h1 doc.create_body {\"above\":2.5,\"below\":2.5,\"height\":10.0,\"width\":10.0} -> {\"created\":[\"f1\"]}\n",
        "+ h2 doc.does_not_exist {}\n",
    );
    let unknown_report = plan::run_program(unknown_cmd, Default::default());
    assert!(!unknown_report.ok);
    assert_eq!(unknown_report.failed_at, Some(1));
    assert!(!unknown_report.rolled_back);
    assert!(unknown_report.diff.is_none());
    assert!(unknown_report.patch.is_none());
    let failing = unknown_report
        .steps
        .iter()
        .find(|step| step.index == 1)
        .expect("step at index 1");
    assert!(!failing.ok);
    let err = failing.error.as_ref().expect("structured error");
    assert_eq!(err["kind"], json!("unknown_command"));
    assert!(
        err["message"]
            .as_str()
            .unwrap_or_default()
            .contains("doc.does_not_exist"),
        "error should name unknown command: {err}"
    );

    // 3. Identity mismatch (`ProgramError::IdentityMismatch`)
    let mismatch = concat!(
        "# cadio-document 2\n",
        "! id test\n",
        "! name Test\n",
        "! units mm\n",
        "+ h1 doc.create_body {\"above\":2.5,\"below\":2.5,\"height\":10.0,\"width\":10.0} -> {\"created\":[\"wrong_id\"]}\n",
    );
    let mismatch_report = plan::run_program(mismatch, Default::default());
    assert!(!mismatch_report.ok);
    assert_eq!(mismatch_report.failed_at, Some(0));
    assert!(!mismatch_report.rolled_back);
    assert!(mismatch_report.diff.is_none());
    assert!(mismatch_report.patch.is_none());
    let err = mismatch_report.steps[0]
        .error
        .as_ref()
        .expect("structured error");
    assert_eq!(err["kind"], json!("identity_mismatch"));
    assert!(
        err["message"]
            .as_str()
            .unwrap_or_default()
            .contains("wrong_id"),
        "error should name expected identity: {err}"
    );
}

#[test]
fn run_against_document_refuses_invalid_base_and_rolls_back_failing_step() {
    let base_text = build_saved_box_document();

    // 1. Invalid base document refuses cleanly with ok: false
    let empty_plan = Plan::default();
    let bad_base = plan::run_against_document(
        "# cadio-document 999\n! id bad\n! name Bad\n! units mm\n",
        &empty_plan,
        Default::default(),
    );
    assert!(!bad_base.ok);
    assert_eq!(bad_base.failed_at, Some(0));
    assert!(!bad_base.rolled_back);
    assert!(bad_base.diff.is_none());
    assert!(bad_base.patch.is_none());

    // 2. Stale `if_revision` against loaded base refuses before running any step
    let stale_plan: Plan = serde_json::from_value(json!({
        "if_revision": 999,
        "steps": [
            { "id": "doc.set_params", "params": { "id": "f1", "params": { "width": 35.0 } } }
        ]
    }))
    .expect("plan");
    let stale_report = plan::run_against_document(&base_text, &stale_plan, Default::default());
    assert!(!stale_report.ok);
    assert_eq!(stale_report.failed_at, Some(0));
    assert!(!stale_report.rolled_back);
    assert!(stale_report.diff.is_none());
    assert!(stale_report.patch.is_none());
    assert_eq!(
        stale_report.steps[0].error.as_ref().unwrap()["kind"],
        json!("stale_revision")
    );

    // 3. Failing step after a mutating step rolls back cleanly, leaves base document untouched,
    //    and omits diff and patch from serialized JSON
    let failing_plan: Plan = serde_json::from_value(json!({
        "steps": [
            { "id": "doc.set_params", "params": { "id": "f1", "params": { "width": 50.0 } } },
            { "id": "doc.nope", "params": {} }
        ]
    }))
    .expect("failing plan");
    let report = plan::run_against_document(&base_text, &failing_plan, Default::default());
    assert!(!report.ok);
    assert_eq!(report.failed_at, Some(1));
    assert!(report.rolled_back, "mutating step 0 must roll back");
    assert!(report.diff.is_none());
    assert!(report.patch.is_none());

    let serialized = serde_json::to_value(&report).expect("serialize");
    assert!(serialized.get("diff").is_none());
    assert!(serialized.get("patch").is_none());

    // Base geometry volume (20 * 30 * 5 = 3000) must remain intact after rollback
    let features = report.document["features"].as_array().expect("features");
    assert_eq!(features.len(), 1);
    let volume = features[0]["volume"].as_f64().expect("volume");
    assert!(
        (volume - 3000.0).abs() < 1e-6,
        "base volume must be untouched after rollback, got {volume}"
    );

    // 4. Post-run comparison failure (e.g., an undoable `doc.load_text` changing document unit)
    //    rolls back cleanly to the base document and omits diff/patch.
    let cm_doc = "# cadio-document 2\n! id other\n! name Other\n! units cm\n";
    let cross_unit_plan: Plan = serde_json::from_value(json!({
        "steps": [
            { "id": "doc.load_text", "params": { "text": cm_doc } }
        ]
    }))
    .expect("cross unit plan");
    let cross_unit = plan::run_against_document(&base_text, &cross_unit_plan, Default::default());
    assert!(!cross_unit.ok);
    assert_eq!(cross_unit.failed_at, Some(1));
    assert!(cross_unit.rolled_back, "cross-unit step must roll back");
    assert!(cross_unit.diff.is_none());
    assert!(cross_unit.patch.is_none());
    assert_eq!(cross_unit.document["unit"], json!("mm"));
    let restored_vol = cross_unit.document["features"][0]["volume"]
        .as_f64()
        .expect("restored volume");
    assert!((restored_vol - 3000.0).abs() < 1e-6);
}

#[test]
fn existing_plan_run_omits_diff_and_patch() {
    let plan: Plan = serde_json::from_value(json!({
        "steps": [
            { "id": "doc.create_body", "params": { "width": 10.0, "height": 10.0, "below": 5.0, "above": 5.0 } }
        ]
    }))
    .expect("plan");
    let report = plan::run(&plan);
    assert!(report.ok);
    assert!(report.diff.is_none());
    assert!(report.patch.is_none());
    let serialized = serde_json::to_value(&report).expect("serialize");
    assert!(serialized.get("diff").is_none());
    assert!(serialized.get("patch").is_none());
}

#[test]
fn cli_cadio_run_document_program_with_sketch_constraints_and_refusals() {
    let dir = TempDir::new("cli-program");
    let data_home = dir.path().join("data");
    std::fs::create_dir_all(&data_home).expect("data dir");

    // 1. Happy path via `.cadio` file containing Wave 13 `doc.set_constraints`
    let constrained_text = build_saved_constrained_profile_document();
    let part_path = dir.path().join("part.cadio");
    std::fs::write(&part_path, &constrained_text).expect("write part.cadio");

    let out = run_cadio_cli(
        dir.path(),
        &data_home,
        &["run", part_path.to_str().unwrap()],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = parse_stdout_json(&out);
    assert_eq!(report["ok"], json!(true));
    assert_eq!(report["rolled_back"], json!(false));
    assert!(report.get("patch").is_none(), "no patch on standalone run");
    assert_eq!(report["diff"]["added"], json!(["f1"]));
    assert_eq!(report["diff"]["removed"], json!([]));
    assert_eq!(report["diff"]["changed"], json!([]));
    assert_eq!(report["diff"]["unchanged"], json!(false));

    let features = report["document"]["features"].as_array().expect("features");
    assert_eq!(features.len(), 1);
    let vol = features[0]["volume"].as_f64().expect("volume");
    assert!(
        (vol - 8000.0).abs() < 1e-3,
        "expected constrained 40x20x10=8000.0, got {vol}"
    );
    assert_eq!(
        features[0]["constraints"].as_array().map(Vec::len),
        Some(7),
        "Wave 13 constraints preserved in cadio run document output"
    );

    // 2. Content auto-detection even without `.cadio` extension
    let header_path = dir.path().join("program_without_ext.txt");
    std::fs::write(&header_path, &constrained_text).expect("write txt");
    let auto_out = run_cadio_cli(
        dir.path(),
        &data_home,
        &["run", header_path.to_str().unwrap()],
    );
    assert_eq!(auto_out.status.code(), Some(0));
    let auto_report = parse_stdout_json(&auto_out);
    assert_eq!(auto_report["ok"], json!(true));
    assert_eq!(auto_report["diff"]["added"], json!(["f1"]));

    // 3. Refusal via CLI exits 1 with structured error
    let bad_path = dir.path().join("bad_version.cadio");
    std::fs::write(
        &bad_path,
        "# cadio-document 999\n! id bad\n! name Bad\n! units mm\n",
    )
    .expect("write bad");
    let bad_out = run_cadio_cli(dir.path(), &data_home, &["run", bad_path.to_str().unwrap()]);
    assert_eq!(bad_out.status.code(), Some(1));
    let bad_report = parse_stdout_json(&bad_out);
    assert_eq!(bad_report["ok"], json!(false));
    assert_eq!(bad_report["failed_at"], json!(0));
    assert_eq!(bad_report["rolled_back"], json!(false));
    assert_eq!(
        bad_report["steps"][0]["error"]["kind"],
        json!("unsupported_schema")
    );

    // 4. Invalid CLI usage prints usage and exits 2
    for bad_args in [
        vec!["run"],
        vec!["run", part_path.to_str().unwrap(), "--base"],
        vec!["run", "--base", part_path.to_str().unwrap()],
        vec!["run", part_path.to_str().unwrap(), "--bogus"],
    ] {
        let usage_out = run_cadio_cli(dir.path(), &data_home, &bad_args);
        assert_eq!(
            usage_out.status.code(),
            Some(2),
            "expected exit 2 for {bad_args:?}"
        );
        let stderr = String::from_utf8_lossy(&usage_out.stderr);
        assert!(
            stderr.contains(
                "usage: cadio run <plan.json | document.cadio> [--base <document.cadio>]"
            ),
            "expected usage message for {bad_args:?}, got {stderr:?}"
        );
    }
}

#[test]
fn cli_cadio_run_plan_against_base_emits_diff_and_patch_that_applies_cleanly() {
    let dir = TempDir::new("cli-base-patch");
    let data_home = dir.path().join("data");
    std::fs::create_dir_all(&data_home).expect("data dir");

    let base_text = build_saved_box_document().replace("! id document", "! id mount");
    let expected_base_digest = Document::parse(&base_text)
        .expect("parse base")
        .digest()
        .to_string();
    let saved_path = dir.path().join("saved.cadio");
    std::fs::write(&saved_path, &base_text).expect("write saved.cadio");

    let edit_plan_path = dir.path().join("edit_plan.json");
    std::fs::write(
        &edit_plan_path,
        serde_json::to_string_pretty(&json!({
            "if_revision": 1,
            "steps": [
                { "id": "doc.set_params", "params": { "id": "f1", "params": { "width": 35.0 } } }
            ]
        }))
        .unwrap(),
    )
    .expect("write edit_plan.json");

    // 1. Happy path: `cadio run edit_plan.json --base saved.cadio`
    let out = run_cadio_cli(
        dir.path(),
        &data_home,
        &[
            "run",
            edit_plan_path.to_str().unwrap(),
            "--base",
            saved_path.to_str().unwrap(),
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = parse_stdout_json(&out);
    assert_eq!(report["ok"], json!(true));
    assert_eq!(report["rolled_back"], json!(false));

    // Exact single-parameter `diff`
    let diff = &report["diff"];
    assert_eq!(diff["unchanged"], json!(false), "{diff}");
    assert_eq!(diff["added"], json!([]), "{diff}");
    assert_eq!(diff["removed"], json!([]), "{diff}");
    let changed = diff["changed"].as_array().expect("changed array");
    assert_eq!(changed.len(), 1, "expected 1 changed parameter: {diff}");
    assert_eq!(changed[0]["id"], json!("f1"));
    assert_eq!(changed[0]["command"], json!("doc.create_body"));
    assert_eq!(changed[0]["parameter"], json!("width"));
    assert_eq!(changed[0]["before"], json!(20.0));
    assert_eq!(changed[0]["after"], json!(35.0));

    let expected_volume = 35.0 * 30.0 * 5.0; // 5250.0
    let run_vol = report["document"]["features"][0]["volume"]
        .as_f64()
        .expect("run volume");
    assert!((run_vol - expected_volume).abs() < 1e-6);

    // Canonical `patch` matching `doc.patch` semantics + `valid: true`
    let patch = &report["patch"];
    assert_eq!(patch["base_digest"], json!(expected_base_digest), "{patch}");
    assert_eq!(patch["valid"], json!(true), "{patch}");
    assert_eq!(patch["drift"], json!([]), "{patch}");
    assert!(
        patch["changes"]
            .as_array()
            .is_some_and(|changes| !changes.is_empty()),
        "patch must list record changes: {patch}"
    );
    let patch_text = patch["text"].as_str().expect("patch text");
    assert_eq!(
        Document::parse(patch_text)
            .expect("canonical patch text parses")
            .to_text(),
        patch_text
    );

    // Applying the emitted patch onto `saved.cadio` via `doc.apply_patch` reproduces
    // identical geometry & volume!
    let patch_file = dir.path().join("emitted_patch.cadio");
    std::fs::write(&patch_file, patch_text).expect("write patch_file");

    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    program::with_data_dir(&data_home, || {
        registry
            .call(
                "doc.open",
                json!({ "path": saved_path.to_str().unwrap() }),
                &mut session,
                &ui,
            )
            .expect("open saved.cadio");
        assert_eq!(program::save(&session).to_text(), base_text);
        let review = registry
            .call(
                "doc.patch",
                json!({ "path": patch_file.to_str().unwrap() }),
                &mut session,
                &ui,
            )
            .expect("doc.patch on emitted patch")
            .result;
        assert_eq!(review["base_digest"], json!(expected_base_digest));
        assert_eq!(review["drift"], json!([]));
        assert_eq!(review["changes"], patch["changes"]);

        registry
            .call(
                "doc.apply_patch",
                json!({"path":patch_file,"base_digest":patch["base_digest"],"expected_digest":patch["digest"]}),
                &mut session,
                &ui,
            )
            .expect("doc.apply_patch succeeds");
        assert_eq!(program::save(&session).to_text(), patch_text);
    });

    assert_eq!(session.features().len(), 1);
    let applied_vol = session.features()[0].volume().expect("applied volume");
    assert!(
        (applied_vol - expected_volume).abs() < 1e-6,
        "expected {expected_volume}, got {applied_vol}"
    );
    assert_eq!(
        session.features()[0].face_count(),
        Some(report["document"]["features"][0]["faces"].as_u64().unwrap() as usize)
    );

    // 2. Also accept `--base <document.cadio> <plan.json>` order
    let swapped_out = run_cadio_cli(
        dir.path(),
        &data_home,
        &[
            "run",
            "--base",
            saved_path.to_str().unwrap(),
            edit_plan_path.to_str().unwrap(),
        ],
    );
    assert_eq!(swapped_out.status.code(), Some(0));
    let swapped_report = parse_stdout_json(&swapped_out);
    assert_eq!(swapped_report["patch"]["text"], json!(patch_text));

    // 3. Failing step against `--base` exits 1, rolls back, keeps base untouched, omits diff/patch
    let fail_plan_path = dir.path().join("fail_plan.json");
    std::fs::write(
        &fail_plan_path,
        serde_json::to_string_pretty(&json!({
            "steps": [
                { "id": "doc.set_params", "params": { "id": "f1", "params": { "width": 99.0 } } },
                { "id": "doc.unknown_step", "params": {} }
            ]
        }))
        .unwrap(),
    )
    .expect("write fail_plan.json");
    let fail_out = run_cadio_cli(
        dir.path(),
        &data_home,
        &[
            "run",
            fail_plan_path.to_str().unwrap(),
            "--base",
            saved_path.to_str().unwrap(),
        ],
    );
    assert_eq!(fail_out.status.code(), Some(1));
    let fail_report = parse_stdout_json(&fail_out);
    assert_eq!(fail_report["ok"], json!(false));
    assert_eq!(fail_report["failed_at"], json!(1));
    assert_eq!(fail_report["rolled_back"], json!(true));
    assert!(fail_report.get("diff").is_none());
    assert!(fail_report.get("patch").is_none());
    let untouched_vol = fail_report["document"]["features"][0]["volume"]
        .as_f64()
        .expect("untouched base volume");
    assert!((untouched_vol - 3000.0).abs() < 1e-6);

    // 4. Absolute path inside cwd inherits `current_dir()` in `allow_paths`
    let export_plan_path = dir.path().join("export_plan.json");
    let stl_out = dir.path().join("out.stl");
    std::fs::write(
        &export_plan_path,
        serde_json::to_string_pretty(&json!({
            "steps": [
                { "id": "doc.export_stl", "params": { "id": "f1", "path": stl_out.to_str().unwrap() } }
            ]
        }))
        .unwrap(),
    )
    .expect("write export_plan.json");
    let export_out = run_cadio_cli(
        dir.path(),
        &data_home,
        &[
            "run",
            export_plan_path.to_str().unwrap(),
            "--base",
            saved_path.to_str().unwrap(),
        ],
    );
    assert_eq!(
        export_out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&export_out.stderr)
    );
    assert!(stl_out.is_file(), "STL file must be written under cwd");

    // 5. Standalone `cadio run <plan.json>` preserves old behavior (diff/patch omitted)
    let standalone_plan_path = dir.path().join("standalone.json");
    std::fs::write(
        &standalone_plan_path,
        serde_json::to_string_pretty(&json!({
            "steps": [
                { "id": "doc.create_body", "params": { "width": 10.0, "height": 10.0, "below": 2.0, "above": 2.0 } }
            ]
        }))
        .unwrap(),
    )
    .expect("write standalone.json");
    let standalone_out = run_cadio_cli(
        dir.path(),
        &data_home,
        &["run", standalone_plan_path.to_str().unwrap()],
    );
    assert_eq!(standalone_out.status.code(), Some(0));
    let standalone_report = parse_stdout_json(&standalone_out);
    assert_eq!(standalone_report["ok"], json!(true));
    assert!(standalone_report.get("diff").is_none());
    assert!(standalone_report.get("patch").is_none());
}

#[test]
fn cli_cadio_run_plan_against_constrained_base_updates_constraints_and_applies_patch() {
    let dir = TempDir::new("cli-constrained-patch");
    let data_home = dir.path().join("data");
    std::fs::create_dir_all(&data_home).expect("data dir");

    let base_text = build_saved_constrained_profile_document();
    let expected_base_digest = Document::parse(&base_text)
        .expect("parse base")
        .digest()
        .to_string();
    let saved_path = dir.path().join("constrained_saved.cadio");
    std::fs::write(&saved_path, &base_text).expect("write constrained_saved.cadio");

    // Update horizontal distance constraint from 40.0 to 50.0 (volume 8000 -> 10000)
    let plan_path = dir.path().join("update_constraints.json");
    std::fs::write(
        &plan_path,
        serde_json::to_string_pretty(&json!({
            "steps": [
                {
                    "id": "doc.set_constraints",
                    "params": {
                        "id": "f1",
                        "constraints": [
                            {"kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0},
                            {"kind": "horizontal", "segment": 0},
                            {"kind": "vertical", "segment": 1},
                            {"kind": "horizontal", "segment": 2},
                            {"kind": "vertical", "segment": 3},
                            {"kind": "distance", "a": 0, "b": 1, "value": 50.0},
                            {"kind": "distance", "a": 1, "b": 2, "value": 20.0}
                        ]
                    }
                }
            ]
        }))
        .unwrap(),
    )
    .expect("write update_constraints.json");

    let out = run_cadio_cli(
        dir.path(),
        &data_home,
        &[
            "run",
            plan_path.to_str().unwrap(),
            "--base",
            saved_path.to_str().unwrap(),
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report = parse_stdout_json(&out);
    assert_eq!(report["ok"], json!(true));
    assert_eq!(report["diff"]["unchanged"], json!(false));
    assert!(
        report["diff"]["changed"].as_array().is_some_and(|rows| rows
            .iter()
            .any(|row| { row["id"] == json!("f1") && row["parameter"] == json!("constraints") })),
        "expected constraints change in diff: {}",
        report["diff"]
    );
    let run_vol = report["document"]["features"][0]["volume"]
        .as_f64()
        .expect("run volume");
    assert!((run_vol - 10000.0).abs() < 1e-3, "got {run_vol}");

    let patch = &report["patch"];
    assert_eq!(patch["base_digest"], json!(expected_base_digest));
    assert_eq!(patch["valid"], json!(true));
    assert_eq!(patch["drift"], json!([]));
    let patch_text = patch["text"].as_str().expect("patch text");
    let patch_file = dir.path().join("constrained_patch.cadio");
    std::fs::write(&patch_file, patch_text).expect("write patch_file");

    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    program::with_data_dir(&data_home, || {
        registry
            .call(
                "doc.open",
                json!({ "path": saved_path.to_str().unwrap() }),
                &mut session,
                &ui,
            )
            .expect("open constrained_saved.cadio");
        registry
            .call(
                "doc.apply_patch",
                json!({"path":patch_file,"base_digest":patch["base_digest"],"expected_digest":patch["digest"]}),
                &mut session,
                &ui,
            )
            .expect("doc.apply_patch");
    });
    let applied_vol = session.features()[0].volume().expect("applied volume");
    assert!(
        (applied_vol - 10000.0).abs() < 1e-3,
        "expected 10000.0, got {applied_vol}"
    );
}

#[test]
fn an_inactive_variant_changes_the_cli_diff_and_the_reviewed_patch() {
    let dir = TempDir::new("variant-review");
    let mut base = Document::parse(&build_saved_box_document()).unwrap();
    base.parameters.insert("width".into(), "20".into());
    base.bindings
        .insert(format!("{}.width", base.program[0].id), "width".into());
    std::fs::write(dir.path().join("base.cadio"), base.to_text()).unwrap();
    std::fs::write(dir.path().join("edit.json"),json!({"steps":[
        {"id":"doc.set_configuration","params":{"name":"wide","parameters":{"width":35},"description":"alternate"}}
    ]}).to_string()).unwrap();
    let out = run_cadio_cli(
        dir.path(),
        &dir.path().join("data"),
        &["run", "edit.json", "--base", "base.cadio"],
    );
    let report = parse_stdout_json(&out);
    assert_eq!(report["ok"], true, "{report}");
    let diff = &report["diff"];
    assert_eq!(diff["unchanged"], false);
    assert_eq!(diff["changed"][0]["id"], "! config wide");
    let patch = &report["patch"];
    assert_eq!(patch["valid"], true, "{patch}");
    assert_eq!(patch["volume_delta"], 0.);
    let change = &patch["changes"][0];
    assert_eq!(change["entity"], diff["changed"][0]["id"]);
    assert_eq!(
        change["after"],
        json!({"description":"alternate","parameters":{"width":35.}})
    );
    assert_eq!(change["after"], diff["changed"][0]["after"]);
}

#[test]
fn patch_totals_count_placed_copies_like_the_product_report() {
    let dir = TempDir::new("placed-review");
    let mut base = Document::parse(&build_saved_box_document()).unwrap();
    base.push(cadio_model::Record::new(
        "mount",
        "doc.occurrence",
        json!({"definition":"f1","quantity":6,"x":80}),
    ));
    std::fs::write(dir.path().join("base.cadio"), base.to_text()).unwrap();
    let plan = json!({"steps":[
        {"id":"doc.set_params","params":{"id":"f1","params":{"width":35}}},
        {"id":"observe.report","params":{}}
    ]});
    std::fs::write(dir.path().join("edit.json"), plan.to_string()).unwrap();
    let out = run_cadio_cli(
        dir.path(),
        &dir.path().join("data"),
        &["run", "edit.json", "--base", "base.cadio"],
    );
    let report = parse_stdout_json(&out);
    assert_eq!(report["ok"], true, "{report}");
    let patch = &report["patch"];
    assert_eq!(patch["valid"], true, "{patch}");
    assert_eq!(patch["volume_before"], 18_000.);
    assert_eq!(patch["volume_after"], 31_500.);
    assert_eq!(patch["volume_delta"], 13_500.);
    assert_eq!(patch["faces_before"], 36);
    assert_eq!(patch["edges_before"], 72);
    for field in ["volume", "faces", "edges"] {
        assert_eq!(
            patch[format!("{field}_after")],
            report["steps"][1]["result"][field]
        );
    }
}

#[test]
fn cli_and_plan_replay_resolve_the_selected_inputs_before_building_or_reviewing() {
    let dir = TempDir::new("resolved-base");
    let mut base = Document::parse(&build_saved_box_document()).unwrap();
    let id = base.program[0].id.clone();
    base.parameters.insert("width".into(), "20".into());
    base.bindings.insert(format!("{id}.width"), "width".into());
    base.configurations.insert(
        "wide".into(),
        cadio_model::Configuration {
            parameters: [("width".into(), 35.)].into(),
            description: None,
        },
    );
    base.active_configuration = Some("wide".into());
    let file = dir.path().join("base.cadio");
    std::fs::write(&file, base.to_text()).unwrap();
    std::fs::write(dir.path().join("edit.json"), r#"{"steps":[]}"#).unwrap();
    let data = dir.path().join("data");
    let commands: &[&[&str]] = &[
        &["run", "base.cadio"],
        &["run", "edit.json", "--base", "base.cadio"],
    ];
    for args in commands {
        let out = run_cadio_cli(dir.path(), &data, args);
        let report = parse_stdout_json(&out);
        assert_eq!(report["ok"], true, "{report}");
        assert_eq!(report["document"]["features"][0]["volume"], 5250.);
        if let Some(patch) = report.get("patch").filter(|p| !p.is_null()) {
            assert_eq!(patch["base_digest"], base.digest().to_string());
            assert_eq!(patch["volume_before"], 5250.);
            let proposal = Document::parse(patch["text"].as_str().unwrap()).unwrap();
            assert_eq!(proposal.program[0].params["width"], 35.);
        }
    }
    base.bindings.insert(format!("{id}.witdh"), "width".into());
    std::fs::write(&file, base.to_text()).unwrap();
    for args in commands {
        let out = run_cadio_cli(dir.path(), &data, args);
        let report = parse_stdout_json(&out);
        assert!(!out.status.success());
        assert_eq!(report["ok"], false);
        assert!(
            report["steps"][0]["error"].to_string().contains("witdh"),
            "{report}"
        );
        assert!(report["patch"].is_null());
    }
}

#[test]
fn cli_plan_review_and_apply_read_the_part_beside_the_document() {
    let dir = TempDir::new("review-links");
    let folder = dir.path().join("assembly");
    std::fs::create_dir(&folder).unwrap();
    let data = dir.path().join("data");
    let child = folder.join("plate.cadio");
    std::fs::write(&child, build_saved_box_document()).unwrap();
    let root = folder.join("frame.cadio");
    let mut driver = cadio_app::session::driver::Driver::new();
    for (id, params) in [
        ("doc.save", json!({"path":root})),
        (
            "doc.link_component",
            json!({"path":"plate.cadio","definition":"motor","place":true,"x":80}),
        ),
        ("doc.save", json!({"path":root})),
    ] {
        driver.call(id, params).unwrap();
    }
    std::fs::write(dir.path().join("edit.json"), r#"{"steps":[]}"#).unwrap();
    let run = |args: &[&str]| {
        let out = run_cadio_cli(dir.path(), &data, args);
        let report = parse_stdout_json(&out);
        assert!(out.status.success(), "{report}");
        report
    };
    let standalone = run(&["run", "assembly/frame.cadio"]);
    assert_eq!(standalone["ok"], true);
    let plan = run(&["run", "edit.json", "--base", "assembly/frame.cadio"]);
    let patch = &plan["patch"];
    assert_eq!(patch["valid"], true, "{patch}");
    assert_eq!(patch["volume_after"], 3000.);
    let proposal = folder.join("proposal.cadio");
    std::fs::write(&proposal, patch["text"].as_str().unwrap()).unwrap();
    let mut target = cadio_app::session::driver::Driver::new();
    let review = target
        .call("doc.patch", json!({"path":proposal}))
        .unwrap()
        .result;
    assert_eq!(review["volume_after"], 3000.);
    target
        .call(
            "doc.apply_patch",
            json!({"path":proposal,"base_digest":review["base_digest"],"expected_digest":review["digest"]}),
        )
        .unwrap();
    assert_eq!(
        target.call("observe.report", json!({})).unwrap().result["volume"],
        3000.
    );
    std::fs::remove_file(child).unwrap();
    let before = program::save(target.session()).to_text();
    assert!(target.call("doc.patch", json!({"path":proposal})).is_err());
    assert_eq!(program::save(target.session()).to_text(), before);
}

#[test]
fn retry_recognises_resolved_dimensions_but_still_checks_the_proposed_source() {
    let dir = TempDir::new("resolved-retry");
    let path = dir.path().join("proposal.cadio");
    let mut proposal = Document::parse(&build_saved_box_document()).unwrap();
    let width = format!("{}.width", proposal.program[0].id);
    proposal.parameters.insert("span".into(), "35".into());
    proposal.bindings.insert(width, "span".into());
    std::fs::write(&path, proposal.to_text()).unwrap();

    let mut driver = cadio_app::session::driver::Driver::new();
    let review = driver
        .call("doc.patch", json!({"path":path}))
        .unwrap()
        .result;
    let args = json!({"path":path, "base_digest":review["base_digest"], "expected_digest":review["digest"]});
    driver.call("doc.apply_patch", args.clone()).unwrap();
    let resolved = program::save(driver.session());
    assert_eq!(resolved.program[0].params["width"], 35.);
    assert_ne!(resolved.digest(), proposal.digest());
    let revision = driver.session().revision();
    driver.call("doc.apply_patch", args.clone()).unwrap();
    assert_eq!(driver.session().revision(), revision);
    assert_eq!(driver.session().undo_depth(), 1);

    // Different recorded inputs that replay to the very same geometry are still a substitution.
    std::fs::write(&path, resolved.to_text()).unwrap();
    let error = driver.call("doc.apply_patch", args).unwrap_err();
    assert!(
        error.to_string().contains("proposed file changed"),
        "{error}"
    );
    assert_eq!(driver.session().revision(), revision);
    assert_eq!(driver.session().undo_depth(), 1);
}

#[test]
fn patch_acceptance_checks_both_reviewed_versions_and_retry_preserves_history() {
    use cadio_app::session::driver::Driver;
    let dir = TempDir::new("reviewed-versions");
    let base = dir.path().join("base.cadio");
    let proposal = dir.path().join("proposal.cadio");
    let mut driver = Driver::new();
    let snapshot = |s: &Session| {
        (
            program::save(s).to_text(),
            s.path().map(str::to_owned),
            s.is_dirty(),
            s.revision(),
            s.undo_depth(),
            s.redo_depth(),
        )
    };
    let edit = |width: f64| json!({"id":"f1","params":{"width":width}});
    driver
        .call(
            "doc.create_body",
            json!({"width":60,"height":36,"below":4,"above":4}),
        )
        .unwrap();
    driver.call("doc.save", json!({"path":base})).unwrap();
    driver.call("doc.set_params", edit(70.)).unwrap();
    let mut proposed = program::save(driver.session());
    proposed.id = cadio_model::DocumentId::new("motor_mount").unwrap();
    std::fs::write(&proposal, proposed.to_text()).unwrap();
    driver
        .call("doc.open", json!({"path":base,"discard":true}))
        .unwrap();
    let review = driver
        .call("doc.patch", json!({"path":proposal}))
        .unwrap()
        .result;
    let args = json!({"path":proposal,"base_digest":review["base_digest"],"expected_digest":review["digest"],"discard":true});
    for field in ["base_digest", "expected_digest"] {
        let mut missing = args.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(driver.call("doc.apply_patch", missing).is_err());
    }
    driver.call("doc.set_params", edit(65.)).unwrap();
    driver.call("doc.save", json!({"path":base})).unwrap();
    let moved = snapshot(driver.session());
    let refused = driver
        .call("doc.apply_patch", args.clone())
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains(review["base_digest"].as_str().unwrap()),
        "{refused}"
    );
    assert!(refused.contains(&program::save(driver.session()).digest().to_string()));
    assert_eq!(snapshot(driver.session()), moved);
    let next = driver
        .call("doc.patch", json!({"path":proposal}))
        .unwrap()
        .result;
    let mut apply = args;
    apply["base_digest"] = next["base_digest"].clone();
    std::fs::copy(&base, &proposal).unwrap();
    assert!(driver.call("doc.apply_patch", apply.clone()).is_err());
    assert_eq!(snapshot(driver.session()), moved);
    std::fs::write(&proposal, next["text"].as_str().unwrap()).unwrap();
    driver.call("doc.apply_patch", apply.clone()).unwrap();
    let applied = snapshot(driver.session());
    assert_eq!(applied.4, moved.4 + 1);
    driver.call("doc.apply_patch", apply).unwrap();
    assert_eq!(snapshot(driver.session()), applied);
    assert_eq!(applied.0, next["text"]);
    driver.call("doc.undo", json!({})).unwrap();
    assert_eq!(program::save(driver.session()).to_text(), moved.0);
}

#[test]
fn patch_undo_and_redo_restore_the_correct_relative_components_and_save_destination() {
    use cadio_app::session::driver::Driver;
    let dir = TempDir::new("patch-location");
    let assembly = |folder: &str, width: f64| {
        let folder = dir.path().join(folder);
        let root = folder.join("mount.cadio");
        let mut d = Driver::new();
        for (command, args) in [
            (
                "doc.create_body",
                json!({"width":width,"height":36,"below":4,"above":4}),
            ),
            ("doc.save", json!({"path":folder.join("plate.cadio")})),
            ("doc.new", json!({})),
            ("doc.save", json!({"path":root})),
            (
                "doc.link_component",
                json!({"path":"plate.cadio","definition":"motor","place":true}),
            ),
            ("doc.save", json!({"path":root})),
        ] {
            d.call(command, args).unwrap();
        }
        root
    };
    let base = assembly("base", 60.);
    let offer = assembly("offer", 70.);
    let mut d = Driver::new();
    d.call("doc.open", json!({"path":base})).unwrap();
    let review = d.call("doc.patch", json!({"path":offer})).unwrap().result;
    d.call("doc.apply_patch",json!({"path":offer,"base_digest":review["base_digest"],"expected_digest":review["digest"]})).unwrap();
    for (command, file, volume) in [("doc.undo", &base, 17280.), ("doc.redo", &offer, 20160.)] {
        d.call(command, json!({})).unwrap();
        assert_eq!(d.session().path(), file.to_str());
        d.call("doc.reload_links", json!({})).unwrap();
        assert_eq!(
            d.call("observe.report", json!({})).unwrap().result["volume"],
            volume
        );
        assert_eq!(
            d.call("doc.save", json!({})).unwrap().result["path"],
            json!(file)
        );
    }
    let copy = offer.with_file_name("copy.cadio");
    d.call("doc.create_body", json!({"width":8})).unwrap();
    d.call("doc.save", json!({"path":copy})).unwrap();
    d.call("doc.undo", json!({})).unwrap();
    assert_eq!(d.session().path(), copy.to_str());
}

#[test]
fn patch_pins_each_link_including_the_parts_inside_a_subassembly() {
    use cadio_app::session::driver::Driver;
    let dir = TempDir::new("reviewed-leaf");
    let leaf = dir.path().join("plate.cadio");
    let original = build_saved_box_document();
    std::fs::write(&leaf, &original).unwrap();
    let mut child = "plate.cadio";
    for (name, file) in [("carrier", "carrier.cadio"), ("module", "module.cadio")] {
        let path = dir.path().join(file);
        let mut d = Driver::new();
        d.call("doc.save", json!({"path":path})).unwrap();
        d.call(
            "doc.link_component",
            json!({"definition":name,"path":child,"place":true}),
        )
        .unwrap();
        d.call("doc.save", json!({"path":path})).unwrap();
        child = file;
    }
    let mut target = Driver::new();
    for file in ["carrier.cadio", "module.cadio"] {
        let path = dir.path().join(file);
        let review = target
            .call("doc.patch", json!({"path":path}))
            .unwrap()
            .result;
        assert_eq!(review["volume_after"], 3000.);
        let args = json!({"path":path,"base_digest":review["base_digest"],"expected_digest":review["digest"]});
        let mut edited = Document::parse(&original).unwrap();
        edited.program[0].params["width"] = json!(37.);
        std::fs::write(&leaf, edited.to_text()).unwrap();
        let err = target
            .call("doc.apply_patch", args.clone())
            .unwrap_err()
            .to_string();
        assert!(err.contains("plate.cadio"), "{err}");
        assert!(target.session().features().is_empty());
        assert_eq!(target.session().undo_depth(), 0);
        std::fs::write(&leaf, &original).unwrap();
        target.call("doc.apply_patch", args).unwrap();
        assert_eq!(
            target.call("observe.report", json!({})).unwrap().result["volume"],
            3000.
        );

        // A patch can remove the entire assembly. Its base still includes the reviewed leaf.
        let empty = dir.path().join("empty.cadio");
        std::fs::write(&empty, program::save(Driver::new().session()).to_text()).unwrap();
        let removal = target
            .call("doc.patch", json!({"path":empty}))
            .unwrap()
            .result;
        let remove = json!({"path":empty, "base_digest":removal["base_digest"],
            "expected_digest":removal["digest"], "discard":true});
        let before = target.session().revision();
        std::fs::write(&leaf, edited.to_text()).unwrap();
        assert!(target.call("doc.apply_patch", remove.clone()).is_err());
        assert_eq!(target.session().revision(), before);
        std::fs::write(&leaf, &original).unwrap();
        target.call("doc.apply_patch", remove).unwrap();
        assert!(target.session().features().is_empty());
        target = Driver::new();
    }
}

#[test]
fn patch_review_explains_a_placement_changed_by_record_order_alone() {
    use cadio_app::session::driver::Driver;
    let dir = TempDir::new("placement-order");
    let path = dir.path().join("mount.cadio");
    let mut d = Driver::new();
    d.call(
        "doc.create_body",
        json!({"width":60,"height":36,"below":4,"above":4}),
    )
    .unwrap();
    for x in [12, 80] {
        d.call("doc.place", json!({"id":"f1","x":x})).unwrap();
    }
    let mut after = program::save(d.session());
    after.program.swap(1, 2);
    std::fs::write(&path, after.to_text()).unwrap();
    let review = d.call("doc.patch", json!({"path":path})).unwrap().result;
    assert_eq!(review["volume_delta"], 0.);
    let changes = review["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["parameter"], "program.after");
    assert_eq!(changes[0]["entity"], "h2");
    assert_eq!(changes[0]["before"], "h1");
    assert_eq!(changes[0]["after"], "h3");
    d.call("doc.apply_patch",json!({"path":path,"base_digest":review["base_digest"],"expected_digest":review["digest"],"discard":true})).unwrap();
    assert_eq!(d.session().features()[0].placement.x, 12.);
    d.call("doc.undo", json!({})).unwrap();
    assert_eq!(d.session().features()[0].placement.x, 80.);
}

#[test]
fn patch_review_names_the_component_even_when_only_its_contents_changed() {
    use cadio_app::session::driver::Driver;
    let dir = TempDir::new("changed-source");
    let mut d = Driver::new();
    let leaf = dir.path().join("plate.cadio");
    let root = dir.path().join("mount.cadio");
    let mut plate = Document::parse(&build_saved_box_document()).unwrap();
    std::fs::write(&leaf, plate.to_text()).unwrap();
    d.call("doc.save", json!({"path":root})).unwrap();
    d.call(
        "doc.link_component",
        json!({"definition":"plate","path":"plate.cadio","place":true}),
    )
    .unwrap();
    d.call("doc.save", json!({"path":root})).unwrap();
    plate.program[0].params["width"] = json!(30.);
    std::fs::write(&leaf, plate.to_text()).unwrap();
    let mut updated = Driver::new();
    updated.call("doc.open", json!({"path":root})).unwrap();
    updated.call("doc.save", json!({"path":root})).unwrap();
    let review = d.call("doc.patch", json!({"path":root})).unwrap().result;
    assert_eq!(review["volume_delta"], 1500.);
    let changes = review["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["entity"], "! link plate");
    assert_eq!(changes[0]["before"]["path"], "plate.cadio");
    assert_ne!(
        changes[0]["before"]["digest"],
        changes[0]["after"]["digest"]
    );
    let accept =
        json!({"path":root,"base_digest":review["base_digest"],"expected_digest":review["digest"]});
    let before = d.session().revision();
    std::fs::write(&leaf, build_saved_box_document()).unwrap();
    assert!(d.call("doc.apply_patch", accept.clone()).is_err());
    assert_eq!(d.session().revision(), before);
    std::fs::write(&leaf, plate.to_text()).unwrap();
    d.call("doc.apply_patch", accept).unwrap();
    assert_eq!(
        d.call("observe.report", json!({})).unwrap().result["volume"],
        4500.
    );
}

#[test]
fn patch_review_and_cli_replay_refuse_actions_outside_document_history() {
    let dir = TempDir::new("program-actions");
    let path = dir.path().join("mount.cadio");
    let output = dir.path().join("unexpected.cadio");
    let mut doc = Document::parse(&build_saved_box_document()).unwrap();
    doc.push(cadio_model::Record::new(
        "h2",
        "doc.save",
        json!({"path":output}),
    ));
    std::fs::write(&path, doc.to_text()).unwrap();
    let mut target = cadio_app::session::driver::Driver::new();
    let refused = target
        .call("doc.patch", json!({"path":path}))
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("doc.save") && refused.contains("h2"),
        "{refused}"
    );
    let out = run_cadio_cli(
        dir.path(),
        &dir.path().join("data"),
        &["run", "mount.cadio"],
    );
    assert!(!out.status.success());
    assert!(parse_stdout_json(&out).to_string().contains("doc.save"));
    assert!(!output.exists());
    assert_eq!(target.session().undo_depth(), 0);
    assert!(target.session().features().is_empty());
}

#[test]
fn patch_pins_imported_bytes_even_when_the_shape_and_record_ids_are_unchanged() {
    use cadio_app::session::driver::Driver;
    let dir = TempDir::new("review-import");
    let step = dir.path().join("part.step");
    let proposal = dir.path().join("offer.cadio");
    let child = dir.path().join("child.cadio");
    for command in [
        "doc.import_step",
        "doc.import_assembly",
        "doc.import_subassembly",
        "doc.link_component",
    ] {
        let mut author = Driver::new();
        author.call("doc.create_body", json!({"width":26})).unwrap();
        if matches!(command, "doc.import_assembly" | "doc.import_subassembly") {
            std::fs::write(
                &step,
                include_bytes!("../../../../fixtures/exchange/assembly-two-plates.step"),
            )
            .unwrap();
        } else {
            let mut part = Driver::new();
            part.call(
                "doc.create_body",
                json!({"width":40,"height":30,"above":4,"below":4}),
            )
            .unwrap();
            part.call("doc.export_step", json!({"path":step})).unwrap();
        }
        if command == "doc.link_component" {
            let mut component = Driver::new();
            component
                .call("doc.import_step", json!({"path":step}))
                .unwrap();
            let mut linked = program::save(component.session());
            linked.parameters.insert("span".into(), "20".into());
            linked.configurations.insert(
                "wide".into(),
                cadio_model::Configuration {
                    parameters: [("span".into(), 25.)].into(),
                    description: None,
                },
            );
            std::fs::write(&child, linked.to_text()).unwrap();
            author.call("doc.save", json!({"path":proposal})).unwrap();
            author
                .call(
                    command,
                    json!({"path":"child.cadio","definition":"plate","place":true,"configuration":"wide"}),
                )
                .unwrap();
        } else {
            author.call(command, json!({"path":step})).unwrap();
        }
        author.call("doc.save", json!({"path":proposal})).unwrap();
        let mut d = Driver::new();
        d.call("doc.create_body", json!({"width":26})).unwrap();
        d.call("doc.create_body", json!({"width":30})).unwrap();
        d.call("doc.undo", json!({})).unwrap();
        let snapshot = |d: &Driver| {
            (
                program::save(d.session()).to_text(),
                d.session().revision(),
                d.session().undo_depth(),
                d.session().redo_depth(),
                d.session().is_dirty(),
                d.session().features().to_vec(),
            )
        };
        let before = snapshot(&d);
        let review = d
            .call("doc.patch", json!({"path":proposal}))
            .unwrap()
            .result;
        assert_eq!(review["drift"], json!([]));
        let args = json!({"path":proposal,"base_digest":review["base_digest"],"expected_digest":review["digest"],"discard":true});
        let bytes = std::fs::read(&step).unwrap();
        let mut changed = bytes.clone();
        changed.extend_from_slice(b"\n");
        std::fs::write(&step, &changed).unwrap();
        assert!(
            d.call("doc.apply_patch", args.clone()).is_err(),
            "{command}"
        );
        assert_eq!(snapshot(&d), before);
        std::fs::remove_file(&step).unwrap();
        assert!(
            d.call("doc.apply_patch", args.clone()).is_err(),
            "{command}"
        );
        assert_eq!(snapshot(&d), before);
        std::fs::write(&step, &bytes).unwrap();
        d.call("doc.apply_patch", args.clone()).unwrap();
        let applied = snapshot(&d);
        d.call("doc.apply_patch", args.clone()).unwrap();
        assert_eq!(snapshot(&d), applied);
        std::fs::write(&step, changed).unwrap();
        assert!(d.call("doc.apply_patch", args).is_err(), "{command} retry");
        assert_eq!(snapshot(&d), applied);
    }
}

#[test]
fn plan_and_review_bind_imports_on_both_sides_of_a_patch() {
    use cadio_app::session::driver::Driver;
    let dir = TempDir::new("plan-import");
    let step = dir.path().join("stock.step");
    let offer = dir.path().join("offer.cadio");
    let make_stock = |width| {
        let mut part = Driver::new();
        part.call(
            "doc.create_body",
            json!({"width":width,"height":30,"above":4,"below":4}),
        )
        .unwrap();
        part.call("doc.export_step", json!({"path":step})).unwrap();
    };
    make_stock(40);
    let mut d = Driver::new();
    d.call("doc.import_step", json!({"path":step})).unwrap();
    let base = program::save(d.session()).to_text();
    let edit: Plan =
        serde_json::from_value(json!({"steps":[{"id":"doc.create_body","params":{"width":25}}]}))
            .unwrap();
    let patch = plan::run_against_document(&base, &edit, Default::default())
        .patch
        .unwrap();
    assert_eq!(patch["valid"], true);
    std::fs::write(&offer, patch["text"].as_str().unwrap()).unwrap();
    let review = d.call("doc.patch", json!({"path":offer})).unwrap().result;
    for key in ["base_digest", "digest"] {
        assert_eq!(review[key], patch[key]);
    }
    let accept = json!({"path":offer,"base_digest":patch["base_digest"],"expected_digest":patch["digest"],"discard":true});
    // A committed preview and a replay of its authored program have one review identity.
    for edit_path in [false, true] {
        let mut preview = Driver::new();
        preview
            .call(
                "doc.begin",
                json!({"command":"doc.import_step","params":{"path":step}}),
            )
            .unwrap();
        if edit_path {
            preview
                .call(
                    "doc.set_pending_param",
                    json!({"key":"path","value":dir.path().join("missing.step")}),
                )
                .unwrap();
            assert!(preview.call("doc.commit_body", json!({})).is_err());
            preview
                .call("doc.set_pending_param", json!({"key":"path","value":step}))
                .unwrap();
        }
        preview.call("doc.commit_body", json!({})).unwrap();
        let saved = program::save(preview.session()).to_text();
        let change = plan::run_against_document(&saved, &edit, Default::default())
            .patch
            .unwrap();
        let file = dir.path().join("preview.cadio");
        std::fs::write(&file, change["text"].as_str().unwrap()).unwrap();
        preview
            .call(
                "doc.apply_patch",
                json!({"path":file,"base_digest":change["base_digest"],
            "expected_digest":change["digest"],"discard":true}),
            )
            .unwrap();
        assert_eq!(preview.session().features().len(), 2);
    }
    // A different base session can have identical authored text and a different solid.
    make_stock(50);
    let mut other = Driver::new();
    other.call("doc.import_step", json!({"path":step})).unwrap();
    assert_eq!(program::save(other.session()).to_text(), base);
    assert!(other.call("doc.apply_patch", accept.clone()).is_err());
    make_stock(40);
    assert!(other.call("doc.apply_patch", accept.clone()).is_err());
    assert_eq!(other.session().features().len(), 1);
    d.call("doc.apply_patch", accept).unwrap();
    assert_eq!(d.session().features().len(), 2);
}

#[test]
fn patch_tracks_the_bytes_used_by_the_last_successful_recipe_rebuild() {
    use cadio_app::session::driver::Driver;
    let dir = TempDir::new("review-rebuild");
    let stock = dir.path().join("stock.step");
    let empty = dir.path().join("empty.cadio");
    std::fs::write(&empty, program::save(Driver::new().session()).to_text()).unwrap();
    let make = |width| {
        let mut part = Driver::new();
        part.call(
            "doc.create_body",
            json!({"width":width,"height":30,"above":4,"below":4}),
        )
        .unwrap();
        part.call("doc.export_step", json!({"path":stock})).unwrap();
        std::fs::read(&stock).unwrap()
    };
    let mut d = Driver::new();
    let original = make(40);
    d.call("doc.import_step", json!({"path":stock})).unwrap();
    let review = |d: &mut Driver| d.call("doc.patch", json!({"path":empty})).map(|v| v.result);
    let first = review(&mut d).unwrap();
    let replacement = make(50);
    let reset = json!({"id":"f1","radius":0});
    d.call("doc.fillet", reset.clone()).unwrap();
    let second = review(&mut d).unwrap();
    assert_eq!(second["volume_before"], 12000.);
    let accept = json!({"path":empty, "base_digest":second["base_digest"],
        "expected_digest":second["digest"], "discard":true});
    std::fs::write(&stock, original).unwrap();
    assert!(d.call("doc.apply_patch", accept.clone()).is_err());
    d.call("doc.undo", json!({})).unwrap();
    assert_eq!(review(&mut d).unwrap()["base_digest"], first["base_digest"]);
    d.call("doc.redo", json!({})).unwrap();
    assert!(review(&mut d).is_err());
    std::fs::write(&stock, b"not STEP").unwrap();
    assert!(d.call("doc.fillet", reset).is_err());
    std::fs::write(&stock, replacement).unwrap();
    d.call("doc.apply_patch", accept).unwrap();
    assert!(d.session().features().is_empty());
}

mod git_merge;
