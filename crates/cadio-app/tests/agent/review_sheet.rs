//! Integration tests for `observe.review_sheet`:
//! - 2x2 contact sheet (`Iso`, `Top`, `Front`, `Right`) + optional section cutaway on a multi-body
//!   assembly with zero revision/undo/view mutation and byte-for-byte determinism;
//! - Negative controls for invalid section axis (`"w"`), non-finite offset, and missing `section`
//!   for `section_path` before rendering or writing;
//! - Path policy (`allow_paths`) enforcement and token hygiene for file outputs and MCP transports;
//! - Declared Rust DSL rule failures reported cleanly in `rule_failures`.

use std::io::Cursor;
use std::path::PathBuf;

use serde_json::{Value, json};

use cadio_app::agent::{Host, Request, Response};
use cadio_app::mcp::{self, Backend, McpMode};

use super::TempDirGuard;

fn decode_base64(input: &str) -> Vec<u8> {
    fn val(b: u8) -> u8 {
        match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            other => panic!("unexpected base64 byte {other}"),
        }
    }
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.as_chunks::<4>().0 {
        let a = val(chunk[0]);
        let b = val(chunk[1]);
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2]);
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3]);
                out.push((c << 6) | d);
            }
        }
    }
    out
}

fn call_host(host: &mut Host, id: &str, params: Value, allow_paths: Vec<PathBuf>) -> Response {
    host.call(Request {
        id: id.to_owned(),
        params,
        token: String::new(),
        if_revision: None,
        allow_paths,
    })
}

fn seed_two_body_assembly(host: &mut Host, overlap: bool) {
    let first = call_host(
        host,
        "doc.create_body",
        json!({ "width": 20.0, "height": 14.0, "below": 5.0, "above": 5.0 }),
        Vec::new(),
    );
    assert!(first.ok, "create first body: {first:?}");
    let first_id = first.result.unwrap()["id"].as_str().unwrap().to_owned();
    let hole = call_host(
        host,
        "doc.cut_hole",
        json!({ "id": first_id, "radius": 3.0 }),
        Vec::new(),
    );
    assert!(hole.ok, "cut hole: {hole:?}");

    let second = call_host(
        host,
        "doc.create_body",
        json!({ "width": 12.0, "height": 10.0, "below": 4.0, "above": 4.0 }),
        Vec::new(),
    );
    assert!(second.ok, "create second body: {second:?}");
    let second_id = second.result.unwrap()["id"].as_str().unwrap().to_owned();

    // Touching cleanly at x = 16.0 (half-widths 10 + 6 = 16), or overlapping at x = 12.0.
    let offset_x = if overlap { 12.0 } else { 16.0 };
    let placed = call_host(
        host,
        "doc.place",
        json!({ "id": second_id, "x": offset_x, "y": 0.0, "z": 0.0 }),
        Vec::new(),
    );
    assert!(placed.ok, "place second body: {placed:?}");
}

#[test]
fn review_sheet_multi_body_assembly_renders_quad_section_is_deterministic_and_read_only() {
    let mut host = Host::new();
    seed_two_body_assembly(&mut host, false);

    let rev_before = host.session().revision();
    let undo_before = host.session().undo_depth();
    let redo_before = host.session().redo_depth();
    let section_before = host.session().view().section();
    let camera_before = *host.session().view().camera();

    let params = json!({
        "width": 256,
        "height": 256,
        "section": { "axis": "z", "offset": 0.0 }
    });
    let first = call_host(
        &mut host,
        "observe.review_sheet",
        params.clone(),
        Vec::new(),
    );
    let second = call_host(&mut host, "observe.review_sheet", params, Vec::new());
    assert!(first.ok, "first review_sheet failed: {first:?}");
    assert!(second.ok, "second review_sheet failed: {second:?}");

    // Read-only invariant: zero mutation to revision, undo/redo stacks, section state, or camera.
    assert_eq!(host.session().revision(), rev_before);
    assert_eq!(host.session().undo_depth(), undo_before);
    assert_eq!(host.session().redo_depth(), redo_before);
    assert_eq!(host.session().view().section(), section_before);
    assert_eq!(*host.session().view().camera(), camera_before);

    let r1 = first.result.expect("first result");
    let r2 = second.result.expect("second result");
    assert_eq!(r1["revision"], json!(rev_before));
    assert_eq!(r1["body_count"], json!(2));
    assert_eq!(r1["clash_count"], json!(0));
    assert_eq!(r1["rule_failures"], json!([]));
    assert_eq!(r1["refusals"], json!([]));
    assert_eq!(r1["clean"], json!(true));
    assert!(r1.get("clashes").is_none());

    // Exact 2x2 tile order (`Iso`, `Top`, `Front`, `Right`) and byte-for-byte determinism.
    assert_eq!(
        r1["sheet"]["views"],
        json!(["iso", "top", "front", "right"])
    );
    assert_eq!(r1["sheet"]["mime"], json!("image/png"));
    assert_eq!(r1["sheet"]["width"], json!(256));
    assert_eq!(r1["sheet"]["height"], json!(256));
    assert_eq!(r1["sheet"]["sha256"], r2["sheet"]["sha256"]);
    assert_eq!(r1["sheet"]["data"], r2["sheet"]["data"]);

    assert_eq!(r1["section"]["axis"], json!("z"));
    assert_eq!(r1["section"]["offset"], json!(0.0));
    assert_eq!(r1["section"]["flip"], json!(false));
    assert_eq!(r1["section"]["mime"], json!("image/png"));
    assert_eq!(r1["section"]["width"], json!(256));
    assert_eq!(r1["section"]["height"], json!(256));
    assert_eq!(r1["section"]["sha256"], r2["section"]["sha256"]);
    assert_eq!(r1["section"]["data"], r2["section"]["data"]);

    let sheet_png = decode_base64(r1["sheet"]["data"].as_str().expect("sheet b64"));
    assert_eq!(
        cadio_model::content_digest(&sheet_png),
        r1["sheet"]["sha256"].as_str().unwrap()
    );
    let sheet_img = image::load_from_memory_with_format(&sheet_png, image::ImageFormat::Png)
        .expect("valid contact-sheet PNG")
        .to_rgba8();
    assert_eq!(sheet_img.dimensions(), (256, 256));

    // Verify every quadrant (`Iso`, `Top`, `Front`, `Right`) contains rendered geometry pixels.
    let bg = [18u8, 18, 20];
    for (name, qx, qy) in [
        ("iso", 0u32, 0u32),
        ("top", 128, 0),
        ("front", 0, 128),
        ("right", 128, 128),
    ] {
        let mut lit = 0usize;
        for y in (qy + 4)..(qy + 124) {
            for x in (qx + 4)..(qx + 124) {
                let p = sheet_img.get_pixel(x, y).0;
                if [p[0], p[1], p[2]] != bg {
                    lit += 1;
                }
            }
        }
        assert!(
            lit > 100,
            "quadrant `{name}` ({qx},{qy}) must contain framed geometry, found {lit} pixels"
        );
    }

    let sec_png = decode_base64(r1["section"]["data"].as_str().expect("section b64"));
    assert_eq!(
        cadio_model::content_digest(&sec_png),
        r1["section"]["sha256"].as_str().unwrap()
    );
    let sec_img = image::load_from_memory_with_format(&sec_png, image::ImageFormat::Png)
        .expect("valid section PNG")
        .to_rgba8();
    assert_eq!(sec_img.dimensions(), (256, 256));
    let sec_lit = sec_img
        .pixels()
        .filter(|p| [p.0[0], p.0[1], p.0[2]] != bg)
        .count();
    assert!(
        sec_lit > 200,
        "section cutaway must contain geometry pixels, found {sec_lit}"
    );
    assert_ne!(
        r1["sheet"]["sha256"], r1["section"]["sha256"],
        "2x2 sheet and section cutaway must be distinct images"
    );

    // Intersecting assembly must surface exact clash_count without mutating view highlight.
    let mut clashing = Host::new();
    seed_two_body_assembly(&mut clashing, true);
    let clash_rev = clashing.session().revision();
    let clash_resp = call_host(
        &mut clashing,
        "observe.review_sheet",
        json!({ "width": 128, "height": 128, "backend": "software" }),
        Vec::new(),
    );
    assert!(
        clash_resp.ok,
        "clashing review_sheet failed: {clash_resp:?}"
    );
    let cr = clash_resp.result.unwrap();
    assert_eq!(clashing.session().revision(), clash_rev);
    assert_eq!(cr["body_count"], json!(2));
    assert_eq!(cr["clash_count"], json!(1));
    assert_eq!(cr["clean"], json!(false));
    assert_eq!(cr["clashes"].as_array().map(Vec::len), Some(1));
    assert!(cr.get("section").is_none());
}

#[test]
fn review_sheet_refuses_invalid_section_axis_and_non_finite_offset_before_rendering() {
    let tmp = TempDirGuard::new("review-sheet-invalid");
    let out_sheet = tmp.path("must_not_exist.png");
    let mut host = Host::new();
    seed_two_body_assembly(&mut host, false);
    let rev_before = host.session().revision();
    let undo_before = host.session().undo_depth();

    // 1. Invalid section axis ("w") -> typed `invalid_params` naming supported axes `x`, `y`, `z`.
    let bad_axis = call_host(
        &mut host,
        "observe.review_sheet",
        json!({
            "width": 128,
            "height": 128,
            "section": { "axis": "w", "offset": 0.0 },
            "path": out_sheet.display().to_string()
        }),
        vec![tmp.0.clone()],
    );
    assert!(!bad_axis.ok, "invalid section axis must fail: {bad_axis:?}");
    let err = bad_axis.error.expect("error object");
    assert_eq!(err["kind"], json!("invalid_params"));
    let msg = err["message"].as_str().expect("error message");
    assert!(
        msg.contains('x') && msg.contains('y') && msg.contains('z'),
        "invalid section axis message must name x, y, z: {msg}"
    );
    assert!(
        !out_sheet.exists(),
        "invalid section axis must refuse before rendering or writing files"
    );

    // 2. Overflow / non-finite section offset -> typed `invalid_params`.
    let bad_offset = call_host(
        &mut host,
        "observe.review_sheet",
        json!({
            "width": 128,
            "height": 128,
            "section": { "axis": "z", "offset": 1.0e40 }
        }),
        Vec::new(),
    );
    assert!(
        !bad_offset.ok,
        "overflow section offset must fail: {bad_offset:?}"
    );
    assert_eq!(
        bad_offset.error.as_ref().unwrap()["kind"],
        json!("invalid_params")
    );

    // 3. `section_path` without `section` -> typed `invalid_params`.
    let orphan_sec_path = call_host(
        &mut host,
        "observe.review_sheet",
        json!({
            "width": 128,
            "height": 128,
            "section_path": tmp.path("orphan_sec.png").display().to_string()
        }),
        vec![tmp.0.clone()],
    );
    assert!(!orphan_sec_path.ok);
    assert_eq!(
        orphan_sec_path.error.as_ref().unwrap()["kind"],
        json!("invalid_params")
    );
    assert!(!tmp.path("orphan_sec.png").exists());

    assert_eq!(host.session().revision(), rev_before);
    assert_eq!(host.session().undo_depth(), undo_before);
}

#[test]
fn review_sheet_enforces_allow_paths_policy_and_writes_deterministic_files() {
    let allowed = TempDirGuard::new("review-sheet-allowed");
    let outside = TempDirGuard::new("review-sheet-outside");

    let mut host = Host::new();
    seed_two_body_assembly(&mut host, false);

    let escaped_sheet = outside.path("escape.png");
    let allowed_sheet = allowed.path("sheet.png");
    let escaped_section = outside.path("escape_section.png");
    let allowed_section = allowed.path("section.png");

    // 1. Escaped `path` -> `path_refused`, zero files written.
    let resp_escape = call_host(
        &mut host,
        "observe.review_sheet",
        json!({ "width": 128, "height": 128, "path": escaped_sheet.display().to_string() }),
        vec![allowed.0.clone()],
    );
    assert!(!resp_escape.ok);
    assert_eq!(
        resp_escape.error.as_ref().unwrap()["kind"],
        json!("path_refused")
    );
    assert!(!escaped_sheet.exists());

    // 2. Allowed `path` + escaped `section_path` -> `path_refused`, NEITHER file written.
    let resp_sec_escape = call_host(
        &mut host,
        "observe.review_sheet",
        json!({
            "width": 128,
            "height": 128,
            "path": allowed_sheet.display().to_string(),
            "section": { "axis": "y", "offset": 0.0 },
            "section_path": escaped_section.display().to_string()
        }),
        vec![allowed.0.clone()],
    );
    assert!(!resp_sec_escape.ok);
    assert_eq!(
        resp_sec_escape.error.as_ref().unwrap()["kind"],
        json!("path_refused")
    );
    assert!(!allowed_sheet.exists());
    assert!(!escaped_section.exists());

    // 3. Relative path -> `path_refused`.
    let resp_rel = call_host(
        &mut host,
        "observe.review_sheet",
        json!({ "width": 128, "height": 128, "path": "relative_sheet.png" }),
        vec![allowed.0.clone()],
    );
    assert!(!resp_rel.ok);
    assert_eq!(
        resp_rel.error.as_ref().unwrap()["kind"],
        json!("path_refused")
    );

    // 4. Empty `allow_paths` with explicit `path` -> `path_refused`.
    let resp_no_allow = call_host(
        &mut host,
        "observe.review_sheet",
        json!({ "width": 128, "height": 128, "path": allowed_sheet.display().to_string() }),
        Vec::new(),
    );
    assert!(!resp_no_allow.ok);
    assert_eq!(
        resp_no_allow.error.as_ref().unwrap()["kind"],
        json!("path_refused")
    );
    assert!(!allowed_sheet.exists());

    // 5. Valid paths inside `allow_paths` write deterministic PNGs and omit inline base64 by default.
    let ok = call_host(
        &mut host,
        "observe.review_sheet",
        json!({
            "width": 128,
            "height": 128,
            "path": allowed_sheet.display().to_string(),
            "section": { "axis": "x", "offset": 0.0 },
            "section_path": allowed_section.display().to_string()
        }),
        vec![allowed.0.clone()],
    );
    assert!(ok.ok, "valid allowed write failed: {ok:?}");
    let res = ok.result.unwrap();
    assert!(
        res["sheet"].get("data").is_none(),
        "file-backed sheet should omit inline base64 by default for token hygiene"
    );
    assert!(
        res["section"].get("data").is_none(),
        "file-backed section should omit inline base64 by default for token hygiene"
    );
    assert_eq!(
        res["sheet"]["path"],
        json!(allowed_sheet.display().to_string())
    );
    assert_eq!(
        res["section"]["path"],
        json!(allowed_section.display().to_string())
    );

    let disk_sheet = std::fs::read(&allowed_sheet).expect("read sheet.png");
    let disk_section = std::fs::read(&allowed_section).expect("read section.png");
    assert_eq!(
        cadio_model::content_digest(&disk_sheet),
        res["sheet"]["sha256"].as_str().unwrap()
    );
    assert_eq!(
        cadio_model::content_digest(&disk_section),
        res["section"]["sha256"].as_str().unwrap()
    );
    assert_eq!(
        disk_sheet.len(),
        res["sheet"]["bytes"].as_u64().unwrap() as usize
    );
    assert_eq!(
        disk_section.len(),
        res["section"]["bytes"].as_u64().unwrap() as usize
    );
    assert_eq!(
        image::load_from_memory_with_format(&disk_sheet, image::ImageFormat::Png)
            .expect("decode disk sheet")
            .to_rgba8()
            .dimensions(),
        (128, 128)
    );
    assert_eq!(
        image::load_from_memory_with_format(&disk_section, image::ImageFormat::Png)
            .expect("decode disk section")
            .to_rgba8()
            .dimensions(),
        (128, 128)
    );
}

#[test]
fn review_sheet_mcp_hoists_sheet_and_section_images_with_token_hygiene() {
    let run_mode = |mode: McpMode, requests: &[Value]| -> Vec<Value> {
        let mut input = String::new();
        for req in requests {
            input.push_str(&serde_json::to_string(req).expect("serialize request"));
            input.push('\n');
        }
        let mut output = Vec::new();
        let mut backend = Backend::headless(None, Vec::new()).expect("headless MCP backend");
        mcp::serve_with_mode(
            Cursor::new(input.into_bytes()),
            &mut output,
            &mut backend,
            &[],
            mode,
        )
        .expect("serve MCP");
        String::from_utf8(output)
            .expect("utf8")
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).expect("jsonrpc reply"))
            .collect()
    };

    // 1. `--raw-tools` mode: emits 2 MCP `image` blocks (sheet + section) and strips base64 from text/structuredContent.
    let raw_replies = run_mode(
        McpMode::RawTools,
        &[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "doc.create_body",
                    "arguments": { "width": 16.0, "height": 12.0, "below": 4.0, "above": 4.0 }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "observe.review_sheet",
                    "arguments": {
                        "width": 128,
                        "height": 128,
                        "backend": "software",
                        "section": { "axis": "z", "offset": 0.0 }
                    }
                }
            }),
        ],
    );
    let raw_res = &raw_replies[2]["result"];
    assert_eq!(raw_res["isError"], json!(false), "{raw_res}");
    let raw_content = raw_res["content"].as_array().expect("raw content");
    let raw_images: Vec<&Value> = raw_content
        .iter()
        .filter(|b| b["type"] == json!("image"))
        .collect();
    assert_eq!(
        raw_images.len(),
        2,
        "raw MCP observe.review_sheet with section must hoist 2 image blocks"
    );
    let raw_text = raw_content
        .iter()
        .find(|b| b["type"] == json!("text"))
        .and_then(|b| b["text"].as_str())
        .expect("raw text block");
    let raw_wire = serde_json::to_string(&raw_replies[2]).unwrap();
    for img in &raw_images {
        assert_eq!(img["mimeType"], json!("image/png"));
        let b64 = img["data"].as_str().expect("image base64");
        assert!(!b64.is_empty());
        assert!(
            !raw_text.contains(b64),
            "raw text block must not duplicate image base64"
        );
        assert_eq!(
            raw_wire.matches(b64).count(),
            1,
            "each image base64 must appear exactly once on the MCP wire"
        );
    }
    let raw_structured = &raw_res["structuredContent"];
    assert_eq!(raw_structured["body_count"], json!(1));
    assert_eq!(raw_structured["clash_count"], json!(0));
    assert_eq!(raw_structured["sheet"]["mime_type"], json!("image/png"));
    assert_eq!(raw_structured["section"]["mime_type"], json!("image/png"));
    assert!(raw_structured["sheet"].get("data").is_none());
    assert!(raw_structured["section"].get("data").is_none());

    // 2. Compact `cmd_exec` mode: hoists both `sheet` and `section` into sibling MCP image blocks.
    let compact_replies = run_mode(
        McpMode::Compact,
        &[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "cmd_exec",
                    "arguments": {
                        "steps": [
                            { "id": "doc.create_body", "params": { "width": 16.0, "height": 12.0, "below": 4.0, "above": 4.0 } },
                            {
                                "id": "observe.review_sheet",
                                "params": {
                                    "width": 128,
                                    "height": 128,
                                    "backend": "software",
                                    "section": { "axis": "z", "offset": 0.0 }
                                }
                            }
                        ]
                    }
                }
            }),
        ],
    );
    let compact_res = &compact_replies[1]["result"];
    assert_eq!(compact_res["isError"], json!(false), "{compact_res}");
    let compact_content = compact_res["content"].as_array().expect("compact content");
    let compact_images: Vec<&Value> = compact_content
        .iter()
        .filter(|b| b["type"] == json!("image"))
        .collect();
    assert_eq!(
        compact_images.len(),
        2,
        "compact cmd_exec observe.review_sheet with section must hoist 2 image blocks"
    );
    let compact_text = compact_content
        .iter()
        .find(|b| b["type"] == json!("text"))
        .and_then(|b| b["text"].as_str())
        .expect("compact text block");
    let compact_wire = serde_json::to_string(&compact_replies[1]).unwrap();
    for img in &compact_images {
        assert_eq!(img["mimeType"], json!("image/png"));
        let b64 = img["data"].as_str().expect("image base64");
        assert!(!compact_text.contains(b64));
        assert_eq!(compact_wire.matches(b64).count(), 1);
    }
    let parsed: Value = serde_json::from_str(compact_text).expect("compact json");
    let sheet_step = &parsed["results"][1]["result"];
    assert_eq!(sheet_step["body_count"], json!(1));
    assert_eq!(sheet_step["sheet"]["mime_type"], json!("image/png"));
    assert_eq!(sheet_step["section"]["mime_type"], json!("image/png"));
    assert!(sheet_step["sheet"].get("data").is_none());
    assert!(sheet_step["section"].get("data").is_none());
}

#[test]
fn review_sheet_reports_declared_dsl_rule_failures_without_mutating_session() {
    let source = r#"
use cadio_design::{Part, Rule, mm};

pub fn thin_plate() -> Part {
    Part::new("thin_plate")
        .box_("body", 20.0, 20.0, 1.0, 1.0)
        .rule(Rule::MinWall(mm(5.0)))
}
"#;
    let mut host = Host::new();
    let applied = call_host(
        &mut host,
        "doc.apply_rust_dsl",
        json!({ "source": source }),
        Vec::new(),
    );
    assert!(applied.ok, "apply_rust_dsl failed: {applied:?}");
    let rev_before = host.session().revision();
    let undo_before = host.session().undo_depth();

    let resp = call_host(
        &mut host,
        "observe.review_sheet",
        json!({ "width": 64, "height": 64, "backend": "software" }),
        Vec::new(),
    );
    assert!(resp.ok, "review_sheet failed: {resp:?}");
    let result = resp.result.unwrap();
    assert_eq!(host.session().revision(), rev_before);
    assert_eq!(host.session().undo_depth(), undo_before);
    assert_eq!(result["body_count"], json!(1));
    assert_eq!(result["clash_count"], json!(0));
    assert_eq!(result["clean"], json!(false));
    let failures = result["rule_failures"].as_array().expect("rule_failures");
    assert!(
        !failures.is_empty(),
        "expected declared MinWall failure in rule_failures, got {result}"
    );
}
