//! Integration tests for zero-GPU headless preview (`view.capture`), exact B-Rep geometric facts
//! (`observe.facts`), assembly contact graph linting (`observe.lint`), and deterministic offline
//! MCP benchmark replay (`nema17_bracket`, `flanged_coupling`, `enclosure_shell`, `bolted_flange`).

use std::io::Cursor;
use std::path::PathBuf;

use serde_json::{Value, json};

use cadio_app::mcp::{self, Backend};
use cadio_app::session::{Registry, Session, UiSnapshot, builtin};

fn decode_base64(input: &str) -> Vec<u8> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.as_chunks::<4>().0 {
        let a = val(chunk[0]).expect("base64 char 0");
        let b = val(chunk[1]).expect("base64 char 1");
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2]).expect("base64 char 2");
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3]).expect("base64 char 3");
                out.push((c << 6) | d);
            }
        }
    }
    out
}

fn call_headless(registry: &Registry, session: &mut Session, id: &str, params: Value) -> Value {
    // Explicitly provide `capture: None` so zero GPU or display server is available.
    let ui = UiSnapshot {
        capture: None,
        ..UiSnapshot::default()
    };
    registry
        .call(id, params, session, &ui)
        .unwrap_or_else(|err| panic!("command `{id}` failed: {err}"))
        .result
}

#[test]
fn headless_software_capture_quad_is_byte_identical_and_read_only() {
    let registry = Registry::new(builtin());
    let mut session = Session::new();

    let created = call_headless(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "above": 2.0, "below": 2.0 }),
    );
    let body_id = created["id"].as_str().expect("body id").to_owned();
    call_headless(
        &registry,
        &mut session,
        "doc.cut_hole",
        json!({ "id": body_id, "radius": 3.0 }),
    );
    let rev_before = session.revision();

    let first = call_headless(
        &registry,
        &mut session,
        "view.capture",
        json!({
            "width": 256,
            "height": 256,
            "backend": "software",
            "view": "quad"
        }),
    );
    let second = call_headless(
        &registry,
        &mut session,
        "view.capture",
        json!({
            "width": 256,
            "height": 256,
            "backend": "software",
            "view": "quad"
        }),
    );

    assert_eq!(
        session.revision(),
        rev_before,
        "view.capture must be read-only"
    );
    assert_eq!(first["mime"], json!("image/png"));
    assert_eq!(first["width"], json!(256));
    assert_eq!(first["height"], json!(256));
    assert_eq!(
        first["data"], second["data"],
        "repeated software view.capture calls must produce byte-identical PNGs"
    );

    let png_bytes = decode_base64(first["data"].as_str().expect("base64 data"));
    let decoded = image::load_from_memory_with_format(&png_bytes, image::ImageFormat::Png)
        .expect("valid PNG bytes")
        .to_rgba8();
    assert_eq!(decoded.dimensions(), (256, 256));

    // Confirm all four quadrants of the contact sheet rendered non-background geometry.
    let bg = [18u8, 18, 20];
    for (qx, qy) in [(0u32, 0u32), (128, 0), (0, 128), (128, 128)] {
        let mut lit = 0usize;
        for y in (qy + 4)..(qy + 124) {
            for x in (qx + 4)..(qx + 124) {
                let p = decoded.get_pixel(x, y).0;
                if [p[0], p[1], p[2]] != bg {
                    lit += 1;
                }
            }
        }
        assert!(
            lit > 100,
            "quadrant ({qx},{qy}) should contain framed geometry, found {lit} pixels"
        );
    }

    // `backend: "auto"` with no GPU hook (`capture: None`) must also succeed via software fallback.
    let auto_cap = call_headless(
        &registry,
        &mut session,
        "view.capture",
        json!({ "width": 128, "height": 128, "backend": "auto", "view": "iso" }),
    );
    assert_eq!(auto_cap["mime"], json!("image/png"));
    assert_eq!(auto_cap["width"], json!(128));
    assert_eq!(auto_cap["height"], json!(128));
    assert_eq!(session.revision(), rev_before);
}

#[test]
fn observe_facts_reports_exact_planes_and_bore_diameter() {
    let registry = Registry::new(builtin());
    let mut session = Session::new();

    let created = call_headless(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "above": 2.0, "below": 2.0 }),
    );
    let body_id = created["id"].as_str().expect("body id").to_owned();
    call_headless(
        &registry,
        &mut session,
        "doc.cut_hole",
        json!({ "id": body_id, "radius": 3.0 }),
    );
    let rev_before = session.revision();

    let facts = call_headless(&registry, &mut session, "observe.facts", json!({}));
    assert_eq!(
        session.revision(),
        rev_before,
        "observe.facts must be read-only"
    );

    let bodies = facts["bodies"].as_array().expect("bodies array");
    assert_eq!(bodies.len(), 1);
    let b = &bodies[0];
    let planes = b["planes"].as_array().expect("planes");
    assert!(planes.iter().any(|p| p["orientation"] == json!("+z")));
    assert!(planes.iter().any(|p| p["orientation"] == json!("-z")));

    let cylinders = b["cylinders"].as_array().expect("cylinders");
    assert_eq!(cylinders.len(), 1);
    assert_eq!(cylinders[0]["kind"], json!("bore"));
    let diameter = cylinders[0]["diameter"].as_f64().expect("diameter");
    assert!(
        (diameter - 6.0).abs() < 1e-9,
        "expected bore diameter 6.0, got {diameter}"
    );
    assert_eq!(cylinders[0]["axis"], json!([0.0, 0.0, 1.0]));
}

#[test]
fn observe_lint_distinguishes_clean_contact_near_gap_and_intersecting() {
    let registry = Registry::new(builtin());

    // 1. Clean single body -> exact `{"clean": true}`.
    let mut single = Session::new();
    call_headless(
        &registry,
        &mut single,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    );
    let lint_single = call_headless(&registry, &mut single, "observe.lint", json!({}));
    assert_eq!(lint_single, json!({ "clean": true }));

    // 2. Cleanly touching assembly (gap 0.0) -> exact `{"clean": true}`.
    let mut clean_asm = Session::new();
    call_headless(
        &registry,
        &mut clean_asm,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    );
    let b2 = call_headless(
        &registry,
        &mut clean_asm,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    );
    call_headless(
        &registry,
        &mut clean_asm,
        "doc.place",
        json!({ "id": b2["id"], "x": 10.0, "y": 0.0, "z": 0.0 }),
    );
    let lint_clean = call_headless(&registry, &mut clean_asm, "observe.lint", json!({}));
    assert_eq!(lint_clean, json!({ "clean": true }));

    // 3. Assembly with CONTACT (gap 0.0), NEAR_GAP (gap 0.05), and INTERSECTING (overlap 1.0).
    let mut mixed = Session::new();
    let f_base = call_headless(
        &registry,
        &mut mixed,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    )["id"]
        .as_str()
        .expect("base id")
        .to_owned();
    let f_touch = call_headless(
        &registry,
        &mut mixed,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    )["id"]
        .as_str()
        .expect("touch id")
        .to_owned();
    call_headless(
        &registry,
        &mut mixed,
        "doc.place",
        json!({ "id": f_touch, "x": 10.0, "y": 0.0, "z": 0.0 }),
    );
    let f_near = call_headless(
        &registry,
        &mut mixed,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    )["id"]
        .as_str()
        .expect("near id")
        .to_owned();
    call_headless(
        &registry,
        &mut mixed,
        "doc.place",
        json!({ "id": f_near, "x": 0.0, "y": 10.05, "z": 0.0 }),
    );
    let f_overlap = call_headless(
        &registry,
        &mut mixed,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    )["id"]
        .as_str()
        .expect("overlap id")
        .to_owned();
    call_headless(
        &registry,
        &mut mixed,
        "doc.place",
        json!({ "id": f_overlap, "x": 0.0, "y": 0.0, "z": 9.0 }),
    );

    let lint_mixed = call_headless(&registry, &mut mixed, "observe.lint", json!({}));
    assert_eq!(lint_mixed["clean"], json!(false));
    let contacts = lint_mixed["contacts"].as_array().expect("contacts array");
    let state_of = |a: &str, b: &str| -> String {
        contacts
            .iter()
            .find(|e| {
                (e["a"] == json!(a) && e["b"] == json!(b))
                    || (e["a"] == json!(b) && e["b"] == json!(a))
            })
            .unwrap_or_else(|| panic!("pair ({a}, {b}) missing from {contacts:?}"))["state"]
            .as_str()
            .expect("state string")
            .to_owned()
    };

    assert_eq!(state_of(&f_base, &f_touch), "CONTACT");
    assert_eq!(state_of(&f_base, &f_near), "NEAR_GAP");
    assert_eq!(state_of(&f_base, &f_overlap), "INTERSECTING");
}

fn run_mcp_session(requests: &[Value], allow: &[PathBuf]) -> (Vec<Value>, usize) {
    let mut input = String::new();
    for req in requests {
        input.push_str(&serde_json::to_string(req).expect("serialize request"));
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
    let raw = String::from_utf8(output).expect("utf8 MCP output");
    let mut responses = Vec::new();
    let mut non_image_bytes = 0usize;
    for line in raw.lines().filter(|l| !l.trim().is_empty()) {
        let parsed: Value = serde_json::from_str(line).expect("valid JSON-RPC response");
        // Track serialized response bytes excluding base64 PNG blobs for text token-budget gating.
        if parsed["result"]["structuredContent"]["mime_type"] != json!("image/png") {
            non_image_bytes += line.len();
        }
        responses.push(parsed);
    }
    (responses, non_image_bytes)
}

fn benchmark_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/benchmarks")
        .join(name)
}

#[test]
fn offline_mcp_benchmark_replay_verifies_geometry_and_token_budgets() {
    let benchmarks_dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/benchmarks");
    let allow = vec![benchmarks_dir.clone()];

    // Expected closed-form primary body volumes from `mechanical_benchmarks.rs`.
    let nema17_f1_expected = {
        let r = 1.5_f64;
        let corner_delta = r * r * (1.0 - std::f64::consts::FRAC_PI_4);
        (42.3 * 6.0 + 42.3 * 6.0 - 5.0 * corner_delta) * 42.3
    };
    let coupling_f1_expected = std::f64::consts::PI
        * 10.0
        * ((32.0_f64 * 32.0 + 32.0 * 28.0 + 28.0 * 28.0) / 3.0 - 10.0 * 10.0);
    let enclosure_lid_expected =
        (100.0 * 65.0 - 4.0 * 16.0 * (1.0 - std::f64::consts::FRAC_PI_4)) * 3.0;

    let file_cases = [
        ("nema17_bracket.cadio", "f1", nema17_f1_expected),
        ("flanged_coupling.cadio", "f1", coupling_f1_expected),
        ("enclosure_shell.cadio", "f5", enclosure_lid_expected),
    ];

    let mut turn_counts = Vec::new();
    let mut byte_budgets = Vec::new();

    for (filename, check_feature, expected_vol) in file_cases {
        let path = benchmark_path(filename);
        let reqs = vec![
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "doc.open",
                    "arguments": { "path": path.display().to_string() }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "observe.document", "arguments": {} }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": { "name": "observe.facts", "arguments": { "id": check_feature } }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": { "name": "observe.lint", "arguments": {} }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {
                    "name": "view.capture",
                    "arguments": { "width": 128, "height": 128, "backend": "software", "view": "quad" }
                }
            }),
        ];

        let (responses, non_image_bytes) = run_mcp_session(&reqs, &allow);
        assert_eq!(responses.len(), reqs.len());
        for resp in responses.iter().skip(1) {
            assert_eq!(
                resp["result"]["isError"],
                json!(false),
                "MCP call failed on {filename}: {resp}"
            );
        }

        // Verify exact closed-form volume on the target feature.
        let doc = &responses[2]["result"]["structuredContent"];
        let feat = doc["features"]
            .as_array()
            .expect("features")
            .iter()
            .find(|f| f["id"] == json!(check_feature))
            .expect("target feature");
        let actual_vol = feat["volume"].as_f64().expect("feature volume");
        assert!(
            (actual_vol - expected_vol).abs() < 1e-2,
            "{filename} `{check_feature}` expected vol {expected_vol}, got {actual_vol}"
        );

        // Verify compiled facts and zero-GPU quad preview succeeded.
        let facts = &responses[3]["result"]["structuredContent"];
        assert_eq!(facts["bodies"].as_array().map(Vec::len), Some(1));
        let cap = &responses[5]["result"]["structuredContent"];
        assert_eq!(cap["mime_type"], json!("image/png"));
        assert_eq!(cap["width"], json!(128));
        assert!(cap.get("data").is_none());

        turn_counts.push(5usize); // 5 tool calls
        byte_budgets.push(non_image_bytes);
    }

    // 4th benchmark: `bolted_flange` built end-to-end via MCP tool calls (revolved flange + report + facts + lint + quad preview).
    let bolted_reqs = vec![
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "doc.revolve",
                "arguments": {
                    "name": "Bolted Flange",
                    "axis": "z",
                    "angle": 360.0,
                    "height": 8.0,
                    "inner": 10.0,
                    "outer": 30.0,
                    "top": 30.0
                }
            }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "observe.report", "arguments": {} }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "observe.facts", "arguments": {} }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": { "name": "observe.lint", "arguments": {} }
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "view.capture",
                "arguments": { "width": 128, "height": 128, "backend": "software", "view": "quad" }
            }
        }),
    ];
    let (bolted_resps, bolted_bytes) = run_mcp_session(&bolted_reqs, &[]);
    for resp in bolted_resps.iter().skip(1) {
        assert_eq!(
            resp["result"]["isError"],
            json!(false),
            "bolted_flange failed: {resp}"
        );
    }
    let expected_flange_vol = std::f64::consts::PI * (30.0_f64.powi(2) - 10.0_f64.powi(2)) * 8.0;
    let actual_flange_vol = bolted_resps[2]["result"]["structuredContent"]["volume"]
        .as_f64()
        .expect("bolted_flange volume");
    assert!(
        (actual_flange_vol - expected_flange_vol).abs() < 1e-2,
        "bolted_flange expected vol {expected_flange_vol}, got {actual_flange_vol}"
    );
    assert_eq!(
        bolted_resps[4]["result"]["structuredContent"],
        json!({ "clean": true }),
        "bolted_flange must pass observe.lint cleanly with zero noise"
    );
    let flange_cyls = bolted_resps[3]["result"]["structuredContent"]["bodies"][0]["cylinders"]
        .as_array()
        .expect("flange cylinders");
    assert!(flange_cyls.iter().any(
        |c| c["kind"] == json!("boss") && (c["diameter"].as_f64().unwrap() - 60.0).abs() < 1e-6
    ));
    assert!(flange_cyls.iter().any(
        |c| c["kind"] == json!("bore") && (c["diameter"].as_f64().unwrap() - 20.0).abs() < 1e-6
    ));

    turn_counts.push(5usize);
    byte_budgets.push(bolted_bytes);

    // Budget ceilings: median tool turns <= 6, every non-image MCP transcript <= 64 KiB.
    turn_counts.sort_unstable();
    let median_turns = turn_counts[turn_counts.len() / 2];
    assert!(
        median_turns <= 6,
        "median tool turns {median_turns} exceeded ceiling 6"
    );
    for (idx, bytes) in byte_budgets.iter().enumerate() {
        assert!(
            *bytes <= 65_536,
            "benchmark #{idx} serialized MCP text response {bytes} bytes exceeded 64 KiB ceiling"
        );
    }
}

#[test]
fn a_declared_seat_distinguishes_contact_from_a_floating_or_penetrating_lid() {
    let registry = Registry::new(builtin());
    let mut session = Session::new();
    for depth in [19., 1.5] {
        call_headless(
            &registry,
            &mut session,
            "doc.create_body",
            json!({"width":100.,"height":65.,"below":depth,"above":depth}),
        );
    }
    call_headless(
        &registry,
        &mut session,
        "doc.fit",
        json!({"a":"f2","b":"f1","declared":0.,"tolerance":0.001}),
    );
    for (z, code) in [
        (20.5, None),
        (22.5, Some("fit_mismatch")),
        (12.5, Some("intersecting")),
        (20.5, None),
    ] {
        call_headless(
            &registry,
            &mut session,
            "doc.place",
            json!({"id":"f2","x":0.,"z":z}),
        );
        let revision = session.revision();
        let lint = call_headless(&registry, &mut session, "observe.lint", json!({}));
        assert_eq!(session.revision(), revision);
        assert_eq!(lint["clean"], code.is_none(), "{z}: {lint}");
        if let Some(code) = code {
            let defect = lint["findings"]
                .as_array()
                .unwrap()
                .iter()
                .find(|f| f["code"] == code)
                .unwrap();
            assert_eq!(defect["bodies"], json!(["f1", "f2"]));
            if code == "fit_mismatch" {
                assert_eq!(defect["value"], 2.);
                assert!(
                    defect["message"]
                        .as_str()
                        .unwrap()
                        .ends_with("measures 2 mm")
                );
            }
        }
    }
}

#[test]
fn a_declared_clearance_is_measured_and_an_unplaced_partner_is_unverified() {
    let registry = Registry::new(builtin());
    let mut session = Session::new();
    for _ in 0..2 {
        call_headless(
            &registry,
            &mut session,
            "doc.create_body",
            json!({"width":10.,"height":10.,"below":1.,"above":1.}),
        );
    }
    call_headless(
        &registry,
        &mut session,
        "doc.place",
        json!({"id":"f2","x":10.125}),
    );
    call_headless(
        &registry,
        &mut session,
        "doc.fit",
        json!({"a":"f1","b":"f2","declared":0.125,"tolerance":0.001}),
    );
    let lint = call_headless(&registry, &mut session, "observe.lint", json!({}));
    assert_eq!(lint["clean"], true, "{lint}");
    call_headless(
        &registry,
        &mut session,
        "doc.set_hidden",
        json!({"id":"f2","hidden":true}),
    );
    let lint = call_headless(&registry, &mut session, "observe.lint", json!({}));
    assert_eq!(lint["clean"], false);
    assert_eq!(lint["findings"][0]["code"], "fit_unverified");
}

#[test]
fn definition_fits_measure_each_visible_copy_and_named_fits_only_the_selected_one() {
    let source = r#"use cadio_design::{Assembly,Part,Placement,mm};
pub fn base()->Part { Part::new("base").box_("block",10.0,10.0,1.0,1.0) }
pub fn cap()->Part { Part::new("cap").box_("stock",10.0,10.0,1.0,1.0) }
pub fn product()->Result<Assembly,String> {
    let mut assembly=Assembly::new("product");
    assembly=assembly.place("base",Placement::at(mm(0.0),mm(0.0),mm(0.0)),1)?;
    assembly=assembly.place("cap",Placement::at(mm(-10.125),mm(0.0),mm(0.0)),1)?;
    assembly=assembly.place("cap",Placement::at(mm(10.125),mm(0.0),mm(0.0)),1)?;
    assembly=assembly.fit("base","cap",mm(0.125),mm(0.001))?;
    Ok(assembly)
}"#;
    let registry = Registry::new(builtin());
    for single in [false, true] {
        let mut session = Session::new();
        let dsl = if single {
            source.replace(
                "fit(\"base\",\"cap\"",
                "fit(\"product/base#1\",\"product/cap#1\"",
            )
        } else {
            source.to_owned()
        };
        let mut call = |id, params| call_headless(&registry, &mut session, id, params);
        call("doc.apply_rust_dsl", json!({"source":dsl}));
        let lint = call("observe.lint", json!({"near_tol":0.25}));
        if single {
            assert_eq!(lint["findings"].as_array().unwrap().len(), 1, "{lint}");
            assert_eq!(lint["findings"][0]["code"], "near_gap", "{lint}");
            assert_eq!(
                lint["findings"][0]["bodies"],
                json!(["product/base#1", "product/cap#2"])
            );
        } else {
            assert_eq!(lint["clean"], true, "{lint}");
        }
        call("doc.place", json!({"id":"product/cap#2","x":12.}));
        let lint = call("observe.lint", json!({"near_tol":0.25}));
        assert_eq!(lint["clean"], single, "{lint}");
        let saved = cadio_app::session::program::save(&session);
        let mut reopened = cadio_app::session::program::replay(&registry, &saved).unwrap();
        let checked = call_headless(
            &registry,
            &mut reopened,
            "observe.lint",
            json!({"near_tol":0.25}),
        );
        assert_eq!(checked, lint);
        if !single {
            assert_eq!(lint["findings"].as_array().unwrap().len(), 1);
            assert_eq!(lint["findings"][0]["code"], "fit_mismatch");
            assert_eq!(
                lint["findings"][0]["bodies"],
                json!(["product/base#1", "product/cap#2"])
            );
        }
        call_headless(
            &registry,
            &mut reopened,
            "doc.place",
            json!({"id":"product/cap#2","x":9.}),
        );
        let highlights = reopened.interfering_entities();
        if single {
            assert!(highlights.is_empty());
        } else {
            assert_eq!(highlights, ["product/base#1", "product/cap#2"]);
        }
    }
}

#[test]
fn lint_reports_the_measured_quantity_and_keeps_estimates_explicit() {
    let registry = Registry::new(builtin());
    // A lateral shift of 1 mm crosses both periodic seams. At 4 mm the
    // tubes meet tangentially on the centre line and require a grid estimate.
    for (major, x, approximate) in [
        (None, 9., false),
        (Some(23.99), 0., false),
        (Some(20.), 1., false),
        (Some(20.), 4., true),
    ] {
        let mut doc = Session::new();
        for radius in [major.map(|_| 20.), major] {
            if let Some(radius) = radius {
                call_headless(
                    &registry,
                    &mut doc,
                    "doc.torus",
                    json!({"major_radius":radius,"minor_radius":2.}),
                );
            } else {
                call_headless(
                    &registry,
                    &mut doc,
                    "doc.create_body",
                    json!({"width":10.,"height":10.,"above":5.,"below":5.}),
                );
            }
        }
        call_headless(&registry, &mut doc, "doc.place", json!({"id":"f2","x":x}));
        let result = call_headless(
            &registry,
            &mut doc,
            "observe.lint",
            json!({"include_contacts":true}),
        );
        let finding = &result["findings"][0];
        let edge = &result["contacts"][0];
        assert_eq!(finding["code"], "intersecting");
        assert_eq!(finding["value"], edge["overlap_volume"]);
        assert_eq!(
            finding["message"].as_str().unwrap().contains("estimated"),
            approximate
        );
        if approximate {
            assert_eq!(edge["overlap_approximate"], true);
            assert!(edge["overlap_depth"].is_null());
            assert!(edge["overlap_resolution"].as_f64().unwrap() > 0.);
        } else if major.is_some() && x > 0. {
            // Integrating the intersection of the two annuli at each z,
            // with radii 20 ± sqrt(4 - z²), gives this independent volume.
            let volume = finding["value"].as_f64().unwrap();
            assert!((volume - 1_261.409_061).abs() < 2e-5, "{edge}");
            assert!((edge["overlap_depth"].as_f64().unwrap() - 4.).abs() < 1e-6);
            assert!(edge["overlap_resolution"].is_null());
        } else if let Some(radius) = major {
            // Revolve the lens at the midpoint of the two minor circles.
            let d: f64 = radius - 20.;
            let height = (16. - d * d).sqrt();
            let area = 8. * (d / 4.).acos() - d * height / 2.;
            let expected = std::f64::consts::PI * (20. + radius) * area;
            assert!(
                (finding["value"].as_f64().unwrap() - expected).abs() < 2e-5,
                "{edge}"
            );
            assert!(
                (edge["overlap_depth"].as_f64().unwrap() - height).abs() < 1e-6,
                "{edge}"
            );
            assert!(edge["overlap_resolution"].is_null());
        } else {
            assert!((edge["overlap_depth"].as_f64().unwrap() - 1.).abs() < 1e-6);
            assert!((finding["value"].as_f64().unwrap() - 100.).abs() < 1e-6);
        }
    }
}

#[test]
fn observe_topology_discovers_top_edges_for_headless_fillet_and_paginates() {
    let registry = Registry::new(builtin());
    let mut session = Session::new();

    let created = call_headless(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    let body_id = created["id"].as_str().expect("body id").to_owned();
    let before = call_headless(&registry, &mut session, "observe.report", json!({}));
    assert!((before["volume"].as_f64().expect("vol") - 2000.0).abs() < 1e-6);

    // 1. Paginated `kind: "all"` returns bounded slice with exact total (6 faces + 12 edges + 8 vertices = 26).
    let page1 = call_headless(
        &registry,
        &mut session,
        "observe.topology",
        json!({ "body_id": body_id, "kind": "all", "offset": 0, "limit": 5 }),
    );
    assert_eq!(page1["total"], json!(26));
    assert_eq!(page1["offset"], json!(0));
    assert_eq!(page1["next_offset"], json!(5));
    assert_eq!(page1["truncated"], json!(true));
    assert_eq!(page1["faces"].as_array().map(Vec::len), Some(5));

    // 2. Discover all 4 top edges (z == 5.0 at both endpoints) via `observe.topology`.
    let edges_resp = call_headless(
        &registry,
        &mut session,
        "observe.topology",
        json!({ "body_id": body_id, "kind": "edges" }),
    );
    assert_eq!(edges_resp["total"], json!(12));
    assert_eq!(edges_resp["truncated"], json!(false));
    let top_edge_ids: Vec<u64> = edges_resp["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .filter(|e| {
            let z0 = e["start"][2].as_f64().unwrap_or_default();
            let z1 = e["end"][2].as_f64().unwrap_or_default();
            (z0 - 5.0).abs() < 1e-6 && (z1 - 5.0).abs() < 1e-6
        })
        .map(|e| e["edge_id"].as_u64().expect("edge_id"))
        .collect();
    assert_eq!(
        top_edge_ids.len(),
        4,
        "box must have 4 top edges: {edges_resp}"
    );

    // 3. Apply `doc.fillet` on a discovered length-20 top edge and verify exact closed-form volume.
    let long_top_edge = edges_resp["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .find(|e| {
            let z0 = e["start"][2].as_f64().unwrap_or_default();
            let z1 = e["end"][2].as_f64().unwrap_or_default();
            let len = e["length"].as_f64().unwrap_or_default();
            (z0 - 5.0).abs() < 1e-6 && (z1 - 5.0).abs() < 1e-6 && (len - 20.0).abs() < 1e-6
        })
        .expect("length-20 top edge");
    let edge_id = long_top_edge["edge_id"].as_u64().expect("edge_id");
    let _filleted = call_headless(
        &registry,
        &mut session,
        "doc.fillet",
        json!({ "id": body_id, "edge_ids": [edge_id], "radius": 1.0 }),
    );
    let after = call_headless(&registry, &mut session, "observe.report", json!({}));
    let after_vol = after["volume"].as_f64().expect("after vol");
    let expected_vol = 2000.0 - 20.0 * (1.0 - std::f64::consts::FRAC_PI_4);
    assert!(
        (after_vol - expected_vol).abs() < 1e-3,
        "expected exact filleted volume {expected_vol}, got {after_vol}"
    );

    // 4. Curved geometry (cylinder): circular rim edge bbox spans full diameter (not collapsed to endpoints)
    //    and face areas are evaluated via the face-aware kernel integrator.
    let cyl = call_headless(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({ "radius": 5.0, "height": 10.0 }),
    );
    let cyl_id = cyl["id"].as_str().expect("cyl id");
    let cyl_topo = call_headless(
        &registry,
        &mut session,
        "observe.topology",
        json!({ "body_id": cyl_id, "kind": "all" }),
    );
    let circle_edge = cyl_topo["edges"]
        .as_array()
        .expect("cyl edges")
        .iter()
        .find(|e| e["curve"] == json!("circle"))
        .expect("circular rim edge");
    let min_x = circle_edge["bbox"][0][0].as_f64().expect("min x");
    let max_x = circle_edge["bbox"][1][0].as_f64().expect("max x");
    assert!(
        (max_x - min_x - 10.0).abs() < 1e-2,
        "circular rim bbox must span full diameter 10.0: {circle_edge}"
    );
    let cyl_face = cyl_topo["faces"]
        .as_array()
        .expect("cyl faces")
        .iter()
        .find(|f| f["surface"] == json!("cylinder"))
        .expect("cylindrical wall face");
    let cyl_area = cyl_face["area"].as_f64().expect("face-aware cylinder area");
    assert!(
        (cyl_area - 2.0 * std::f64::consts::PI * 5.0 * 10.0).abs() < 1e-2,
        "expected cylindrical face area 100π, got {cyl_area}"
    );
}

#[test]
fn observe_lint_check_connectivity_detects_floating_bodies_and_disconnected_subassemblies() {
    let registry = Registry::new(builtin());
    let mut session = Session::new();

    // Two touching bodies form 1 connected component.
    let b1 = call_headless(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    )["id"]
        .as_str()
        .expect("b1")
        .to_owned();
    let b2 = call_headless(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    )["id"]
        .as_str()
        .expect("b2")
        .to_owned();
    call_headless(
        &registry,
        &mut session,
        "doc.place",
        json!({ "id": b2, "x": 10.0, "y": 0.0, "z": 0.0 }),
    );

    let connected = call_headless(
        &registry,
        &mut session,
        "observe.lint",
        json!({ "check_connectivity": true }),
    );
    assert_eq!(connected["clean"], json!(true), "{connected}");
    assert_eq!(connected["component_count"], json!(1));
    assert_eq!(connected["touching_body_count"], json!(2));
    assert!(connected.get("floating_bodies").is_none());

    // Add a detached floating body far away -> fails with `floating_body`.
    let b_float = call_headless(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    )["id"]
        .as_str()
        .expect("b_float")
        .to_owned();
    call_headless(
        &registry,
        &mut session,
        "doc.place",
        json!({ "id": b_float, "x": 80.0, "y": 0.0, "z": 0.0 }),
    );

    // Add a second touching pair far away -> fails with `disconnected_component`.
    let b_sub1 = call_headless(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    )["id"]
        .as_str()
        .expect("b_sub1")
        .to_owned();
    let b_sub2 = call_headless(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    )["id"]
        .as_str()
        .expect("b_sub2")
        .to_owned();
    call_headless(
        &registry,
        &mut session,
        "doc.place",
        json!({ "id": b_sub1, "x": 0.0, "y": 80.0, "z": 0.0 }),
    );
    call_headless(
        &registry,
        &mut session,
        "doc.place",
        json!({ "id": b_sub2, "x": 10.0, "y": 80.0, "z": 0.0 }),
    );

    let broken = call_headless(
        &registry,
        &mut session,
        "observe.lint",
        json!({ "check_connectivity": true }),
    );
    assert_eq!(broken["clean"], json!(false), "{broken}");
    assert_eq!(broken["component_count"], json!(3));
    assert_eq!(broken["touching_body_count"], json!(4));
    assert_eq!(broken["floating_bodies"], json!([b_float]));
    let findings = broken["findings"].as_array().expect("findings");
    assert!(
        findings
            .iter()
            .any(|f| f["code"] == "floating_body" && f["bodies"] == json!([b_float])),
        "expected floating_body finding for {b_float}: {broken}"
    );
    assert!(
        findings.iter().any(
            |f| f["code"] == "disconnected_component" && f["bodies"] == json!([b_sub1, b_sub2])
        ),
        "expected disconnected_component finding for [{b_sub1}, {b_sub2}]: {broken}"
    );
    let _ = b1;
}

#[test]
fn observe_lint_check_connectivity_flags_mated_pair_with_air_gap() {
    let registry = Registry::new(builtin());
    let mut session = Session::new();

    let b1 = call_headless(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    )["id"]
        .as_str()
        .expect("b1")
        .to_owned();
    let b2 = call_headless(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 10.0, "height": 10.0, "above": 5.0, "below": 5.0 }),
    )["id"]
        .as_str()
        .expect("b2")
        .to_owned();
    // Fasten b2 with a 0.4 mm physical air gap from b1 along +Z.
    call_headless(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "gapped_fasten",
            "parent": { "entity": b1, "origin": [0.0, 0.0, 5.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
            "child": { "entity": b2, "origin": [0.0, 0.0, -5.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
            "kind": { "kind": "fastened", "offset": [0.0, 0.0, 0.4], "angles": [0.0, 0.0, 0.0] }
        }),
    );

    let report = call_headless(
        &registry,
        &mut session,
        "observe.lint",
        json!({ "check_connectivity": true }),
    );
    assert_eq!(report["clean"], json!(false), "{report}");
    assert_eq!(report["component_count"], json!(2), "{report}");
    let mut expected_pair = vec![b1.clone(), b2.clone()];
    expected_pair.sort();
    assert_eq!(
        report["mated_with_air_gap"],
        json!([expected_pair]),
        "{report}"
    );
    let findings = report["findings"].as_array().expect("findings");
    assert!(
        findings
            .iter()
            .any(|f| f["code"] == "mated_with_air_gap" && f["bodies"] == json!(expected_pair)),
        "expected mated_with_air_gap finding: {report}"
    );
}
