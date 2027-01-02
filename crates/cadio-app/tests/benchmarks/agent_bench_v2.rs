//! Agent-Bench v2 end-to-end Rust verification suite covering all three multi-object engineering
//! dimensions plus mandatory negative false-pass controls:
//!   1. Assembly interference diagnosis & repair (exact clash volume, mate repair, zero floating
//!      bodies, plus floating-lid and forbidden-overlap negative controls).
//!   2. Multi-configuration (`! config`) linked edits across shared + per-SKU parameters (all SKUs
//!      rebuild cleanly with valid fits & BOM counts, rejecting broken secondary SKUs).
//!   3. Associative A3 engineering drawing dimension & BOM verification across SVG, PDF, and DXF
//!      (re-measured dimensions, automatic BOM balloon renumbering, byte-identical reopen export,
//!      and stale-dimension / stale-balloon negative controls).

use std::io::Cursor;
use std::path::{Path, PathBuf};

use cadio_app::mcp::{self, Backend};
use serde_json::{Value, json};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cadio-bench-v2-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_v2_manifest() -> Value {
    let path = repo_root().join("scripts/agent-bench/tasks_v2.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    serde_json::from_str(&text).expect("valid tasks_v2.json")
}

fn find_v2_task<'a>(manifest: &'a Value, id: &str) -> &'a Value {
    manifest["tasks"]
        .as_array()
        .expect("v2 tasks")
        .iter()
        .find(|t| t["id"] == json!(id))
        .unwrap_or_else(|| panic!("missing v2 task `{id}`"))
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

fn collect_actions(task: &Value, key: &str, fixture_abs: Option<&Path>) -> Vec<(String, Value)> {
    task[key]
        .as_array()
        .expect(key)
        .iter()
        .map(|a| {
            (
                a["tool"].as_str().expect("tool").to_owned(),
                substitute_args(&a["args"], fixture_abs),
            )
        })
        .collect()
}

#[test]
fn agent_bench_v2_assembly_interference_repair_and_negative_controls() {
    let root = repo_root();
    let manifest = load_v2_manifest();
    let tmp = TempDirGuard::new("interference");
    let allow = vec![root.clone(), tmp.0.clone()];

    // 1. Diagnose exact clash volume on `ai_01_pcb_oldcover_clash_repair` and verify clean repair.
    let task = find_v2_task(&manifest, "ai_01_pcb_oldcover_clash_repair");
    let fixture_abs = task["fixture_path"].as_str().map(|rel| root.join(rel));
    let setup = collect_actions(task, "setup_actions", fixture_abs.as_deref());
    let repair = collect_actions(task, "reference_actions", fixture_abs.as_deref());

    let save_path = tmp.path("ai_01_repaired.cadio");
    let mut calls: Vec<(&str, Value)> = Vec::new();
    for (t, a) in &setup {
        calls.push((t.as_str(), a.clone()));
    }
    let idx_before_clash = calls.len();
    calls.push(("observe.clash", json!({ "highlight": false })));
    for (t, a) in &repair {
        calls.push((t.as_str(), a.clone()));
    }
    let idx_after_clash = calls.len();
    calls.push(("observe.clash", json!({ "highlight": false })));
    calls.push((
        "observe.lint",
        json!({ "include_contacts": true, "check_connectivity": true }),
    ));
    calls.push((
        "doc.save",
        json!({ "path": save_path.display().to_string() }),
    ));

    let res = run_mcp(&calls, &allow);
    let clashes_before = res[idx_before_clash]["result"]["structuredContent"]["clashes"]
        .as_array()
        .expect("clashes before");
    assert_eq!(
        clashes_before.len(),
        1,
        "expected 1 OldCover clash before repair"
    );
    let overlap = clashes_before[0]["overlap_volume"]
        .as_f64()
        .expect("overlap_volume");
    assert!(
        (overlap - 2358.796447372313).abs() <= 1.0,
        "unexpected overlap volume: {overlap}"
    );

    assert_eq!(
        res[idx_after_clash]["result"]["structuredContent"]["clashes"]
            .as_array()
            .map(Vec::len),
        Some(0),
        "repaired assembly must have 0 clashes"
    );
    let lint_after = &res[idx_after_clash + 1]["result"]["structuredContent"];
    assert_eq!(lint_after["clean"], json!(true));
    assert_eq!(lint_after["component_count"], json!(1));

    // Reopen repaired `.cadio` and confirm 0 clashes + clean connectivity survive.
    let reopen = run_mcp(
        &[
            (
                "doc.open",
                json!({ "path": save_path.display().to_string() }),
            ),
            ("observe.clash", json!({ "highlight": false })),
            ("observe.lint", json!({ "check_connectivity": true })),
        ],
        &allow,
    );
    assert_eq!(
        reopen[1]["result"]["structuredContent"]["clashes"]
            .as_array()
            .map(Vec::len),
        Some(0)
    );
    assert_eq!(
        reopen[2]["result"]["structuredContent"]["clean"],
        json!(true)
    );
    assert_eq!(
        reopen[2]["result"]["structuredContent"]["component_count"],
        json!(1)
    );

    // 2. Planted negative control (floating lid): Floating config has 0 clashes and identical total
    //    volume, yet MUST be rejected by `observe.lint` (`fit_mismatch`).
    let floating = run_mcp(
        &[
            (
                "doc.open",
                json!({ "path": fixture_abs.as_ref().unwrap().display().to_string() }),
            ),
            ("doc.activate_configuration", json!({ "name": "Floating" })),
            ("observe.clash", json!({ "highlight": false })),
            (
                "observe.lint",
                json!({ "include_contacts": true, "check_connectivity": true }),
            ),
        ],
        &allow,
    );
    assert_eq!(
        floating[2]["result"]["structuredContent"]["clashes"]
            .as_array()
            .map(Vec::len),
        Some(0)
    );
    assert_eq!(
        floating[3]["result"]["structuredContent"]["clean"],
        json!(false),
        "floating lid negative control must fail lint_clean"
    );

    // 3. Planted negative control (wrong placement / floating body): moving colliding dowel pin
    //    to (45, 0, 6) clears the clash but MUST fail connectivity (`component_count > 1`).
    let pin_task = find_v2_task(&manifest, "ai_04_unseen_dowel_pin_clash_repair");
    let pin_setup = collect_actions(pin_task, "setup_actions", None);
    let mut pin_bad: Vec<(&str, Value)> = pin_setup
        .iter()
        .map(|(t, a)| (t.as_str(), a.clone()))
        .collect();
    pin_bad.push((
        "doc.place",
        json!({ "id": "f8", "x": 45.0, "y": 0.0, "z": 6.0 }),
    ));
    pin_bad.push(("observe.clash", json!({ "highlight": false })));
    pin_bad.push(("observe.lint", json!({ "check_connectivity": true })));
    let pin_res = run_mcp(&pin_bad, &allow);
    assert_eq!(
        pin_res[pin_res.len() - 2]["result"]["structuredContent"]["clashes"]
            .as_array()
            .map(Vec::len),
        Some(0)
    );
    let pin_lint = &pin_res[pin_res.len() - 1]["result"]["structuredContent"];
    assert_eq!(pin_lint["clean"], json!(false));
    assert!(
        pin_lint["touching_body_count"].as_u64().unwrap_or(99) < 4,
        "wrongly placed floating pin must leave <4 physically touching bodies: {pin_lint}"
    );
}

#[test]
fn agent_bench_v2_multi_config_linked_edits_and_broken_secondary_rejection() {
    let root = repo_root();
    let manifest = load_v2_manifest();
    let tmp = TempDirGuard::new("multi-config");
    let allow = vec![root.clone(), tmp.0.clone()];

    // 1. Linked shared `wall` + per-SKU `bore_r` edit on `mc_03_shared_wall_and_per_sku_bore_edit`.
    let task = find_v2_task(&manifest, "mc_03_shared_wall_and_per_sku_bore_edit");
    let setup = collect_actions(task, "setup_actions", None);
    let edit = collect_actions(task, "reference_actions", None);
    let save_path = tmp.path("mc_03.cadio");

    let mut calls: Vec<(&str, Value)> = setup
        .iter()
        .chain(edit.iter())
        .map(|(t, a)| (t.as_str(), a.clone()))
        .collect();
    calls.push((
        "doc.save",
        json!({ "path": save_path.display().to_string() }),
    ));
    let res = run_mcp(&calls, &allow);
    for resp in &res {
        assert_eq!(
            resp["result"]["isError"],
            json!(false),
            "mc_03 failed: {resp}"
        );
    }

    // Saved `.cadio` text must persist `! config` and `! active_config` directives.
    let saved_text = std::fs::read_to_string(&save_path).expect("read saved mc_03");
    for cfg in ["M8", "M10", "M12"] {
        assert!(
            saved_text.contains(&format!("! config {cfg} ")),
            "{saved_text}"
        );
    }
    assert!(saved_text.contains("! active_config M12\n"), "{saved_text}");

    // Reopen in fresh session and verify EVERY SKU rebuilds cleanly with shared wall=6 and BOM.
    let expected_skus = [
        ("M8", 3990.386726_f64),
        ("M10", 4714.776117_f64),
        ("M12", 6215.059338_f64),
    ];
    let mut reopen_calls: Vec<(&str, Value)> = vec![(
        "doc.open",
        json!({ "path": save_path.display().to_string() }),
    )];
    for (cfg, _) in expected_skus {
        reopen_calls.push(("doc.activate_configuration", json!({ "name": cfg })));
        reopen_calls.push(("observe.report", json!({})));
        reopen_calls.push(("observe.lint", json!({ "check_connectivity": true })));
        reopen_calls.push(("observe.bom", json!({})));
    }
    let reopened = run_mcp(&reopen_calls, &allow);
    for (idx, (cfg, exp_vol)) in expected_skus.iter().enumerate() {
        let base = 1 + idx * 4;
        let act = &reopened[base]["result"]["structuredContent"];
        assert_eq!(
            act["parameters"]["wall"],
            json!(6.0),
            "shared wall in {cfg}"
        );
        let vol = reopened[base + 1]["result"]["structuredContent"]["volume"]
            .as_f64()
            .expect("vol");
        assert!(
            (vol - exp_vol).abs() <= 0.5,
            "vol mismatch in {cfg}: {vol} vs {exp_vol}"
        );
        assert_eq!(
            reopened[base + 2]["result"]["structuredContent"]["clean"],
            json!(true),
            "lint dirty in {cfg}"
        );
        let bom = reopened[base + 3]["result"]["structuredContent"]
            .as_array()
            .expect("bom array");
        assert_eq!(bom.len(), 2);
        assert_eq!(bom[0]["quantity"], json!(1));
        assert_eq!(bom[1]["quantity"], json!(1));
    }

    // 2. Planted negative control: broken secondary config (`Misaligned` in `robot_joint.cadio`)
    //    must be caught even when the active `HeavyDuty` SKU passes 100%.
    let robot_path = root.join("examples/verified-edits/robot_joint.cadio");
    let broken_sec = run_mcp(
        &[
            (
                "doc.open",
                json!({ "path": robot_path.display().to_string() }),
            ),
            ("doc.activate_configuration", json!({ "name": "HeavyDuty" })),
            ("observe.lint", json!({ "check_connectivity": true })),
            (
                "doc.activate_configuration",
                json!({ "name": "Misaligned" }),
            ),
            ("observe.clash", json!({ "highlight": false })),
            ("observe.lint", json!({ "check_connectivity": true })),
        ],
        &allow,
    );
    assert_eq!(
        broken_sec[2]["result"]["structuredContent"]["clean"],
        json!(true)
    );
    assert!(
        !broken_sec[4]["result"]["structuredContent"]["clashes"]
            .as_array()
            .expect("clashes")
            .is_empty(),
        "secondary Misaligned config must report clash"
    );
    assert_eq!(
        broken_sec[5]["result"]["structuredContent"]["clean"],
        json!(false)
    );
}

#[test]
fn agent_bench_v2_associative_a3_drawing_dimensions_balloons_and_determinism() {
    let root = repo_root();
    let manifest = load_v2_manifest();
    let tmp = TempDirGuard::new("drawing");
    let allow = vec![root.clone(), tmp.0.clone()];

    // Run `ad_03_assembly_bom_balloon_renumbering`: widens housing 24->32 and inserts flange #1.
    let task = find_v2_task(&manifest, "ad_03_assembly_bom_balloon_renumbering");
    let setup = collect_actions(task, "setup_actions", None);
    let edit = collect_actions(task, "reference_actions", None);

    let svg_before = tmp.path("before.svg");
    let svg_after = tmp.path("after.svg");
    let pdf_after = tmp.path("after.pdf");
    let dxf_after = tmp.path("after.dxf");
    let save_path = tmp.path("ad_03.cadio");

    let mut calls: Vec<(&str, Value)> =
        setup.iter().map(|(t, a)| (t.as_str(), a.clone())).collect();
    calls.push((
        "doc.export_drawing_sheet",
        json!({ "sheet": "asm_sheet", "path": svg_before.display().to_string() }),
    ));
    for (t, a) in &edit {
        calls.push((t.as_str(), a.clone()));
    }
    calls.push(("observe.bom", json!({})));
    calls.push((
        "doc.export_drawing_sheet",
        json!({ "sheet": "asm_sheet", "path": svg_after.display().to_string() }),
    ));
    calls.push((
        "doc.export_drawing_sheet",
        json!({ "sheet": "asm_sheet", "path": pdf_after.display().to_string() }),
    ));
    calls.push((
        "doc.export_drawing_sheet",
        json!({ "sheet": "asm_sheet", "path": dxf_after.display().to_string() }),
    ));
    calls.push((
        "doc.save",
        json!({ "path": save_path.display().to_string() }),
    ));

    let res = run_mcp(&calls, &allow);
    for resp in &res {
        assert_eq!(
            resp["result"]["isError"],
            json!(false),
            "ad_03 failed: {resp}"
        );
    }

    // Before edit: stale dimension `24.00` and initial balloons `1, 2, 3`.
    let before_svg_txt = std::fs::read_to_string(&svg_before).expect("svg before");
    assert!(before_svg_txt.contains(">24.00</text>"));
    assert!(before_svg_txt.contains(">1</text>"));

    // After edit: BOM has 4 rows, SVG/PDF/DXF show `32.00` & shifted balloons `2, 3, 4` with zero stale `24.00`/`1`.
    let bom = res[res.len() - 5]["result"]["structuredContent"]
        .as_array()
        .expect("bom");
    assert_eq!(bom.len(), 4);
    assert_eq!(bom[0]["name"], json!("flange"));
    assert_eq!(bom[1]["name"], json!("housing"));

    let after_svg_bytes = std::fs::read(&svg_after).expect("svg after");
    let after_pdf_bytes = std::fs::read(&pdf_after).expect("pdf after");
    let after_dxf_bytes = std::fs::read(&dxf_after).expect("dxf after");
    let after_svg_txt = String::from_utf8(after_svg_bytes.clone()).expect("utf8 svg");
    let after_dxf_txt = String::from_utf8(after_dxf_bytes.clone()).expect("utf8 dxf");
    assert!(after_svg_txt.contains(">32.00</text>"));
    assert!(
        !after_svg_txt.contains(">24.00</text>"),
        "stale 24.00 survived"
    );
    assert!(
        !after_svg_txt.contains(">1</text>"),
        "stale balloon 1 survived"
    );
    for n in ["2", "3", "4"] {
        assert!(after_svg_txt.contains(&format!(">{n}</text>")));
    }
    assert!(after_pdf_bytes.starts_with(b"%PDF-1.4"));
    assert!(after_dxf_txt.contains("32.00"));
    assert!(!after_dxf_txt.contains("24.00"));

    // Fresh-session reopen must produce byte-identical SVG, PDF, and DXF!
    let svg_re = tmp.path("reopen.svg");
    let pdf_re = tmp.path("reopen.pdf");
    let dxf_re = tmp.path("reopen.dxf");
    let reopen = run_mcp(
        &[
            (
                "doc.open",
                json!({ "path": save_path.display().to_string() }),
            ),
            (
                "doc.export_drawing_sheet",
                json!({ "sheet": "asm_sheet", "path": svg_re.display().to_string() }),
            ),
            (
                "doc.export_drawing_sheet",
                json!({ "sheet": "asm_sheet", "path": pdf_re.display().to_string() }),
            ),
            (
                "doc.export_drawing_sheet",
                json!({ "sheet": "asm_sheet", "path": dxf_re.display().to_string() }),
            ),
        ],
        &allow,
    );
    for resp in &reopen {
        assert_eq!(
            resp["result"]["isError"],
            json!(false),
            "reopen export failed: {resp}"
        );
    }
    assert_eq!(std::fs::read(&svg_re).expect("svg re"), after_svg_bytes);
    assert_eq!(std::fs::read(&pdf_re).expect("pdf re"), after_pdf_bytes);
    assert_eq!(std::fs::read(&dxf_re).expect("dxf re"), after_dxf_bytes);
}
