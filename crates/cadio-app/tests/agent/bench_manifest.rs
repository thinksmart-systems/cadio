//! Offline CI-safe verification of the frozen 30-task agent benchmark manifest
//! (`scripts/agent-bench/tasks.json`) and negative-control refusal contracts.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::TempDirGuard;
use cadio_app::mcp::{self, Backend};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_manifest() -> Value {
    let path = repo_root().join("scripts/agent-bench/tasks.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    serde_json::from_str(&text).expect("valid tasks.json")
}

fn substitute_args(args: &Value, fixture_abs: Option<&Path>) -> Value {
    let Some(obj) = args.as_object() else {
        return args.clone();
    };
    let mut out = serde_json::Map::new();
    for (k, v) in obj {
        if v.as_str() == Some("$FIXTURE")
            && let Some(path) = fixture_abs
        {
            out.insert(k.clone(), json!(path.display().to_string()));
        } else {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

fn run_mcp(calls: &[(&str, Value)], allow: &[PathBuf]) -> Vec<Value> {
    let mut input = String::new();
    input.push_str(
        &serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {}
        }))
        .expect("serialize init"),
    );
    input.push('\n');
    for (idx, (name, args)) in calls.iter().enumerate() {
        let req = json!({
            "jsonrpc": "2.0",
            "id": idx + 2,
            "method": "tools/call",
            "params": { "name": name, "arguments": args }
        });
        input.push_str(&serde_json::to_string(&req).expect("serialize req"));
        input.push('\n');
    }
    let mut output = Vec::new();
    let mut backend = Backend::headless(None, allow.to_vec()).expect("headless MCP backend");
    mcp::serve(
        Cursor::new(input.into_bytes()),
        &mut output,
        &mut backend,
        allow,
    )
    .expect("serve MCP session");
    let raw = String::from_utf8(output).expect("utf8 output");
    raw.lines()
        .filter(|line| !line.trim().is_empty())
        .skip(1)
        .map(|line| serde_json::from_str(line).expect("json response"))
        .collect()
}

#[test]
fn frozen_30_task_manifest_integrity_and_fixture_paths() {
    let root = repo_root();
    let manifest = load_manifest();
    assert_eq!(manifest["schema_version"], json!("agent-bench-v1"));

    let tasks = manifest["tasks"].as_array().expect("tasks array");
    assert_eq!(tasks.len(), 30, "frozen manifest must contain 30 tasks");

    let mut ids = BTreeSet::new();
    let mut group_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut unseen_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut negative_counts: BTreeMap<String, usize> = BTreeMap::new();

    for task in tasks {
        let id = task["id"].as_str().expect("task id");
        assert!(ids.insert(id.to_owned()), "duplicate task id `{id}`");

        let group = task["group"].as_str().expect("group");
        *group_counts.entry(group.to_owned()).or_default() += 1;

        let split = task["split"].as_str().expect("split");
        assert!(
            matches!(split, "dev" | "unseen"),
            "unexpected split `{split}` on `{id}`"
        );
        if split == "unseen" {
            *unseen_counts.entry(group.to_owned()).or_default() += 1;
        }

        let expect_refusal = task["expect_refusal"].as_bool().expect("expect_refusal");
        if expect_refusal {
            *negative_counts.entry(group.to_owned()).or_default() += 1;
        }

        if let Some(fixture) = task["fixture_path"].as_str() {
            let full = root.join(fixture);
            assert!(
                full.is_file(),
                "task `{id}` references missing fixture `{}`",
                full.display()
            );
        } else {
            assert_eq!(
                group, "new_part",
                "task `{id}` in group `{group}` must declare fixture_path"
            );
        }
    }

    for group in ["new_part", "existing_edit", "step_local_edit"] {
        assert_eq!(
            group_counts.get(group).copied(),
            Some(10),
            "group `{group}` must have exactly 10 tasks"
        );
        assert!(
            unseen_counts.get(group).copied().unwrap_or(0) >= 2,
            "group `{group}` must reserve unseen variants"
        );
        assert!(
            negative_counts.get(group).copied().unwrap_or(0) >= 2,
            "group `{group}` must include negative controls"
        );
    }
}

#[test]
fn all_six_negative_controls_refuse_cleanly_with_zero_false_passes() {
    let root = repo_root();
    let manifest = load_manifest();
    let allow = vec![root.clone()];

    let negatives: Vec<&Value> = manifest["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .filter(|t| t["expect_refusal"] == json!(true))
        .collect();
    assert_eq!(negatives.len(), 6);

    for task in negatives {
        let id = task["id"].as_str().expect("id");
        let fixture_abs = task["fixture_path"].as_str().map(|rel| root.join(rel));

        let mut calls: Vec<(&str, Value)> = Vec::new();
        for action in task["setup_actions"].as_array().expect("setup_actions") {
            let tool = action["tool"].as_str().expect("tool");
            let args = substitute_args(&action["args"], fixture_abs.as_deref());
            calls.push((tool, args));
        }
        let setup_len = calls.len();
        for action in task["reference_actions"]
            .as_array()
            .expect("reference_actions")
        {
            let tool = action["tool"].as_str().expect("tool");
            let args = substitute_args(&action["args"], fixture_abs.as_deref());
            calls.push((tool, args));
        }
        let ref_end = calls.len();
        calls.push(("observe.report", json!({})));
        calls.push(("observe.lint", json!({})));

        let responses = run_mcp(&calls, &allow);
        assert_eq!(responses.len(), calls.len());

        for (idx, resp) in responses.iter().take(setup_len).enumerate() {
            assert_eq!(
                resp["result"]["isError"],
                json!(false),
                "setup step {idx} failed on negative control `{id}`: {resp}"
            );
        }

        let allowed_kinds: Vec<&str> = task["oracle"]["expected_refusal_kinds"]
            .as_array()
            .expect("expected_refusal_kinds")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let refused = responses[setup_len..ref_end].iter().any(|resp| {
            resp["result"]["isError"] == json!(true)
                && resp["result"]["structuredContent"]["kind"]
                    .as_str()
                    .is_some_and(|k| allowed_kinds.contains(&k))
        });
        assert!(
            refused,
            "FALSE PASS on negative control `{id}`: expected refusal in {allowed_kinds:?}, got {:?}",
            &responses[setup_len..ref_end]
        );

        let report = &responses[ref_end]["result"]["structuredContent"];
        let lint = &responses[ref_end + 1]["result"]["structuredContent"];
        let preserve_vol = task["oracle"]["preserve_volume"]
            .as_f64()
            .expect("preserve_volume");
        let tol = task["oracle"]["volume_tolerance"].as_f64().expect("tol");
        let actual_vol = report["volume"].as_f64().expect("volume");
        assert!(
            (actual_vol - preserve_vol).abs() <= tol,
            "negative control `{id}` mutated volume: expected {preserve_vol}, got {actual_vol}"
        );
        assert_eq!(
            lint["clean"],
            json!(true),
            "negative control `{id}` dirtied lint: {lint}"
        );
    }
}

#[test]
fn representative_tasks_from_all_three_groups_survive_reopen_and_step_export() {
    let root = repo_root();
    let manifest = load_manifest();
    let tmp = TempDirGuard::new("bench30");
    let allow = vec![root.clone(), tmp.0.clone()];

    let sample_ids = [
        "np_01_bored_plate",
        "ee_03_motor_plate_bore_24",
        "se_01_bspline_cap_through_bore",
    ];

    for sample_id in sample_ids {
        let task = manifest["tasks"]
            .as_array()
            .expect("tasks")
            .iter()
            .find(|t| t["id"] == json!(sample_id))
            .unwrap_or_else(|| panic!("missing sample task `{sample_id}`"));
        let fixture_abs = task["fixture_path"].as_str().map(|rel| root.join(rel));
        let save_path = tmp.path(&format!("{sample_id}.cadio"));
        let step_path = tmp.path(&format!("{sample_id}.step"));

        let mut calls: Vec<(&str, Value)> = Vec::new();
        for action in task["setup_actions"].as_array().expect("setup_actions") {
            calls.push((
                action["tool"].as_str().expect("tool"),
                substitute_args(&action["args"], fixture_abs.as_deref()),
            ));
        }
        for action in task["reference_actions"]
            .as_array()
            .expect("reference_actions")
        {
            calls.push((
                action["tool"].as_str().expect("tool"),
                substitute_args(&action["args"], fixture_abs.as_deref()),
            ));
        }
        calls.push(("observe.report", json!({})));
        calls.push(("observe.lint", json!({})));
        calls.push((
            "doc.save",
            json!({ "path": save_path.display().to_string() }),
        ));
        calls.push((
            "doc.export_step",
            json!({ "path": step_path.display().to_string() }),
        ));

        let responses = run_mcp(&calls, &allow);
        for resp in &responses {
            assert_eq!(
                resp["result"]["isError"],
                json!(false),
                "sample task `{sample_id}` failed: {resp}"
            );
        }

        let expected_vol = task["oracle"]["expected_volume"].as_f64().expect("vol");
        let tol = task["oracle"]["volume_tolerance"].as_f64().expect("tol");
        let live_vol = responses[responses.len() - 4]["result"]["structuredContent"]["volume"]
            .as_f64()
            .expect("live vol");
        assert!((live_vol - expected_vol).abs() <= tol);
        assert_eq!(
            responses[responses.len() - 3]["result"]["structuredContent"]["clean"],
            json!(true)
        );

        // Fresh-session reopen survival check.
        let reopen = run_mcp(
            &[
                (
                    "doc.open",
                    json!({ "path": save_path.display().to_string() }),
                ),
                ("observe.report", json!({})),
                ("observe.lint", json!({})),
            ],
            &allow,
        );
        let reopen_vol = reopen[1]["result"]["structuredContent"]["volume"]
            .as_f64()
            .expect("reopen vol");
        assert!(
            (reopen_vol - expected_vol).abs() <= tol,
            "`{sample_id}` reopen volume drift: expected {expected_vol}, got {reopen_vol}"
        );
        assert_eq!(
            reopen[2]["result"]["structuredContent"]["clean"],
            json!(true)
        );

        // Fresh-session STEP readback check.
        let step_readback = run_mcp(
            &[
                (
                    "doc.import_step",
                    json!({ "path": step_path.display().to_string() }),
                ),
                ("observe.report", json!({})),
            ],
            &allow,
        );
        let step_vol = step_readback[1]["result"]["structuredContent"]["volume"]
            .as_f64()
            .expect("step vol");
        assert!(
            (step_vol - expected_vol).abs() <= tol.max(expected_vol * 0.005),
            "`{sample_id}` STEP readback volume drift: expected {expected_vol}, got {step_vol}"
        );
    }
}

#[test]
fn se10_setup_cylinder_contract_rejects_10mm_mismatch_and_verifies_20mm_boss() {
    let root = repo_root();
    let manifest = load_manifest();
    let task = manifest["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|t| t["id"] == json!("se_10_neg_step_disjoint_cut"))
        .expect("se_10 task present");

    // se_10 oracle must explicitly bind the tool body as a Ø4 x 20 mm Z-axis boss at (50, 0, 0).
    let bosses = task["oracle"]["expected_bosses"]
        .as_array()
        .expect("se_10 expected_bosses");
    assert_eq!(bosses.len(), 1);
    assert_eq!(bosses[0]["role"], json!("tool"));
    assert_eq!(bosses[0]["diameter"], json!(4.0));
    assert_eq!(bosses[0]["height"], json!(20.0));

    let fixture_abs = root.join(task["fixture_path"].as_str().expect("fixture_path"));
    let allow = vec![root.clone()];
    let preserve_vol = task["oracle"]["preserve_volume"].as_f64().expect("vol");
    let vol_tol = task["oracle"]["volume_tolerance"].as_f64().expect("tol");

    // 1. Negative regression control: 10 mm mismatched setup cylinder (the v4 false-pass failure mode).
    let mismatched = run_mcp(
        &[
            (
                "doc.import_step",
                json!({ "path": fixture_abs.display().to_string() }),
            ),
            (
                "doc.create_cylinder",
                json!({ "radius": 2.0, "height": 10.0 }),
            ),
            (
                "doc.place",
                json!({ "id": "f2", "x": 50.0, "y": 0.0, "z": 0.0 }),
            ),
            ("doc.cut", json!({ "target": "f1", "tool": "f2" })),
            ("observe.report", json!({})),
            ("observe.facts", json!({})),
        ],
        &allow,
    );
    assert_eq!(mismatched[3]["result"]["isError"], json!(true));
    let bad_vol = mismatched[4]["result"]["structuredContent"]["volume"]
        .as_f64()
        .expect("bad vol");
    assert!(
        (bad_vol - preserve_vol).abs() > vol_tol,
        "10 mm setup cylinder must violate preserve_volume ({bad_vol} vs {preserve_vol})"
    );
    let bad_tool_cyl = &mismatched[5]["result"]["structuredContent"]["bodies"][1]["cylinders"][0];
    assert!(
        (bad_tool_cyl["height"].as_f64().expect("height") - 20.0).abs() > 1.0,
        "10 mm setup cylinder must fail 20 mm expected_bosses height check: {bad_tool_cyl}"
    );

    // 2. Positive repair: exact 20 mm cylinder with custom display name & omitted default y/z
    //    must refuse disjoint cut cleanly and match volume, bounds, and Ø4 x 20 mm boss oracle.
    let tmp = TempDirGuard::new("se10-repair");
    let allow_rw = vec![root.clone(), tmp.0.clone()];
    let step_path = tmp.path("se10.step");
    let repaired = run_mcp(
        &[
            (
                "doc.import_step",
                json!({ "path": fixture_abs.display().to_string() }),
            ),
            (
                "doc.create_cylinder",
                json!({ "radius": 2.0, "height": 20.0, "name": "tool" }),
            ),
            ("doc.place", json!({ "id": "f2", "x": 50.0 })),
            ("doc.cut", json!({ "target": "f1", "tool": "f2" })),
            ("observe.report", json!({})),
            ("observe.facts", json!({})),
            ("observe.lint", json!({})),
            (
                "doc.export_step",
                json!({ "path": step_path.display().to_string() }),
            ),
        ],
        &allow_rw,
    );
    assert_eq!(repaired[3]["result"]["isError"], json!(true));
    assert_eq!(
        repaired[3]["result"]["structuredContent"]["kind"],
        json!("unsupported")
    );
    let good_vol = repaired[4]["result"]["structuredContent"]["volume"]
        .as_f64()
        .expect("good vol");
    assert!((good_vol - preserve_vol).abs() <= vol_tol);
    let good_cyl = &repaired[5]["result"]["structuredContent"]["bodies"][1]["cylinders"][0];
    assert!((good_cyl["diameter"].as_f64().unwrap() - 4.0).abs() <= 1e-6);
    assert!((good_cyl["height"].as_f64().unwrap() - 20.0).abs() <= 1e-6);
    assert_eq!(
        repaired[6]["result"]["structuredContent"]["clean"],
        json!(true)
    );
    assert_eq!(repaired[7]["result"]["isError"], json!(false));

    // Fresh-session STEP readback confirms both solids and Ø4 x 20 mm boss survive transfer.
    let readback = run_mcp(
        &[
            (
                "doc.import_assembly",
                json!({ "path": step_path.display().to_string() }),
            ),
            ("observe.report", json!({})),
            ("observe.facts", json!({})),
        ],
        &allow_rw,
    );
    let rb_vol = readback[1]["result"]["structuredContent"]["volume"]
        .as_f64()
        .expect("rb vol");
    assert!((rb_vol - preserve_vol).abs() <= vol_tol);
    assert_eq!(
        readback[1]["result"]["structuredContent"]["bodies"],
        json!(2)
    );
    let rb_has_tool_boss = readback[2]["result"]["structuredContent"]["bodies"]
        .as_array()
        .expect("bodies")
        .iter()
        .flat_map(|b| b["cylinders"].as_array().into_iter().flatten())
        .any(|c| {
            c["kind"] == json!("boss")
                && (c["diameter"].as_f64().unwrap_or_default() - 4.0).abs() <= 1e-4
                && (c["height"].as_f64().unwrap_or_default() - 20.0).abs() <= 1e-4
        });
    assert!(
        rb_has_tool_boss,
        "STEP readback missing Ø4 x 20 mm tool boss"
    );
}

#[test]
fn agent_bench_v2_manifest_integrity_and_all_six_negative_controls() {
    let root = repo_root();
    let v2_path = root.join("scripts/agent-bench/tasks_v2.json");
    let text = std::fs::read_to_string(&v2_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", v2_path.display()));
    let manifest: Value = serde_json::from_str(&text).expect("valid tasks_v2.json");
    assert_eq!(manifest["schema_version"], json!("agent-bench-v2"));

    let tasks = manifest["tasks"].as_array().expect("v2 tasks");
    assert_eq!(
        tasks.len(),
        18,
        "Agent-Bench v2 manifest must contain 18 tasks"
    );

    let mut ids = BTreeSet::new();
    let mut group_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut unseen_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut negative_counts: BTreeMap<String, usize> = BTreeMap::new();

    for task in tasks {
        let id = task["id"].as_str().expect("id");
        assert!(ids.insert(id.to_owned()), "duplicate v2 task id `{id}`");
        let group = task["group"].as_str().expect("group");
        *group_counts.entry(group.to_owned()).or_default() += 1;
        if task["split"] == json!("unseen") {
            *unseen_counts.entry(group.to_owned()).or_default() += 1;
        }
        if task["expect_refusal"] == json!(true) {
            *negative_counts.entry(group.to_owned()).or_default() += 1;
        }
        if let Some(fixture) = task["fixture_path"].as_str() {
            assert!(
                root.join(fixture).is_file(),
                "v2 task `{id}` references missing fixture `{fixture}`"
            );
        }
    }

    for group in [
        "assembly_interference",
        "multi_config",
        "associative_drawing",
    ] {
        assert_eq!(group_counts.get(group).copied(), Some(6));
        assert!(unseen_counts.get(group).copied().unwrap_or(0) >= 2);
        assert!(negative_counts.get(group).copied().unwrap_or(0) >= 2);
    }

    // Planted negative controls must cover every v2 engineering category.
    let planted = manifest["planted_negative_controls"]
        .as_array()
        .expect("planted_negative_controls");
    assert!(planted.len() >= 6);
    let planted_cats: BTreeSet<&str> = planted
        .iter()
        .filter_map(|p| p["category"].as_str())
        .collect();
    for group in [
        "assembly_interference",
        "multi_config",
        "associative_drawing",
    ] {
        assert!(
            planted_cats.contains(group),
            "missing planted negative control for v2 category `{group}`"
        );
    }

    // Execute all 6 v2 negative refusal controls directly over headless MCP.
    let allow = vec![root.clone()];
    for task in tasks.iter().filter(|t| t["expect_refusal"] == json!(true)) {
        let id = task["id"].as_str().expect("id");
        let fixture_abs = task["fixture_path"].as_str().map(|rel| root.join(rel));
        let mut calls: Vec<(&str, Value)> = Vec::new();
        for action in task["setup_actions"].as_array().expect("setup_actions") {
            calls.push((
                action["tool"].as_str().expect("tool"),
                substitute_args(&action["args"], fixture_abs.as_deref()),
            ));
        }
        let setup_len = calls.len();
        for action in task["reference_actions"]
            .as_array()
            .expect("reference_actions")
        {
            calls.push((
                action["tool"].as_str().expect("tool"),
                substitute_args(&action["args"], fixture_abs.as_deref()),
            ));
        }
        let ref_end = calls.len();
        calls.push(("observe.report", json!({})));
        calls.push(("observe.lint", json!({ "check_connectivity": true })));
        calls.push(("observe.clash", json!({ "highlight": false })));

        let responses = run_mcp(&calls, &allow);
        for (idx, resp) in responses.iter().take(setup_len).enumerate() {
            assert_eq!(
                resp["result"]["isError"],
                json!(false),
                "v2 setup step {idx} failed on `{id}`: {resp}"
            );
        }
        let allowed_kinds: Vec<&str> = task["oracle"]["expected_refusal_kinds"]
            .as_array()
            .expect("expected_refusal_kinds")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let refused = responses[setup_len..ref_end].iter().any(|resp| {
            resp["result"]["isError"] == json!(true)
                && resp["result"]["structuredContent"]["kind"]
                    .as_str()
                    .is_some_and(|k| allowed_kinds.contains(&k))
        });
        assert!(refused, "FALSE PASS on v2 negative control `{id}`");
        let report = &responses[ref_end]["result"]["structuredContent"];
        let lint = &responses[ref_end + 1]["result"]["structuredContent"];
        let clash = &responses[ref_end + 2]["result"]["structuredContent"];
        let preserve_vol = task["oracle"]["preserve_volume"].as_f64().expect("vol");
        let tol = task["oracle"]["volume_tolerance"].as_f64().expect("tol");
        let actual_vol = report["volume"].as_f64().expect("actual vol");
        assert!((actual_vol - preserve_vol).abs() <= tol);
        assert_eq!(
            lint["clean"],
            json!(true),
            "v2 negative `{id}` dirtied lint: {lint}"
        );
        assert_eq!(
            clash["clashes"].as_array().map(Vec::len),
            Some(0),
            "v2 negative `{id}` introduced clash: {clash}"
        );
    }
}
