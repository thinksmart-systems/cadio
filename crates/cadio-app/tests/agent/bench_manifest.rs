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
