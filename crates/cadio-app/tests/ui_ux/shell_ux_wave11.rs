//! Wave 11 desktop shell integration tests:
//! 1. Viewport × Source bidirectional link (`text_pane` + `design_pane`), boolean operand face
//!    linking (`flange` / `Session::face_owner`), `for`-loop `loop_line`, non-mutating source-line
//!    hover highlighting, and live non-mutating source literal scrub preview/commit/cancel/refusal.
//! 2. Reviewable agent patch 3D diff workbench (`doc.patch` green/red/amber GPU & CPU overlays,
//!    `ΔV`/counts/parameter/drift readouts, `patch:bar`, drift refusal, single-step undoable
//!    `patch:accept` / `diff:patch_accept`, and zero-mutation `patch:reject` / `Escape`).
//! 3. Interactive `agent_pane` journal timeline (`agent:filter:*`, `agent:locate:{index}`, and
//!    strictly guarded `agent:undo:{index}` with out-of-order refusal).
//! 4. Structured P5 refusal fallback cards (`outcome:refusal_card` wrapping `panel:refusal`, concrete
//!    recovery actions + clean omission on non-numeric/targetless refusals + socket refusals).

use std::path::PathBuf;

use cadio_app::Shell;
use cadio_app::agent::{self, Request};
use cadio_app::gpu::HighlightKind;
use cadio_app::handles;
use cadio_app::session::program::{replay, save};
use cadio_app::session::{HandleInfo, Registry, builtin};
use cadio_model::Document;
use cadio_viewer::{Pick, Viewport};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext};
use serde_json::{Value, json};

fn shell_with_scale(
    cx: &mut TestAppContext,
    dir: Option<PathBuf>,
) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        let mut shell = Shell::with_dark(true, window, cx);
        if let Some(agent_dir) = dir {
            shell.set_agent_directory(agent_dir);
            shell.set_frame_pump(false);
        }
        shell
    });
    let focus = cx.update(|_, cx| view.read(cx).focus_handle());
    cx.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    cx.update(|_, cx| view.update(cx, |shell, _| shell.report_scale(1.0)));
    cx.update(|window, cx| window.render_frame(cx));
    (view, cx)
}

fn frame(cx: &mut gpui_kit::VisualTestContext) {
    cx.update(|window, cx| window.render_frame(cx));
}

fn call(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    let out = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
    });
    frame(cx);
    out
}

fn press(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    name: &str,
) -> Result<Value, Value> {
    call(cx, view, "system.press", json!({ "name": name }))
}

fn snapshot(cx: &mut gpui_kit::VisualTestContext) -> Vec<HandleInfo> {
    cx.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) -> HandleInfo {
    snapshot(cx)
        .into_iter()
        .find(|handle| handle.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) -> bool {
    snapshot(cx).iter().any(|handle| handle.name == name)
}

fn centre(handle: &HandleInfo) -> gpui_kit::Point<gpui_kit::Pixels> {
    gpui_kit::point(
        gpui_kit::px(handle.x + handle.width / 2.0),
        gpui_kit::px(handle.y + handle.height / 2.0),
    )
}

fn line_number_containing(text: &str, needle: &str) -> usize {
    text.lines()
        .enumerate()
        .find_map(|(idx, line)| line.contains(needle).then_some(idx + 1))
        .unwrap_or_else(|| panic!("missing `{needle}` in source:\n{text}"))
}

fn fixture_copy_of(tag: &str, fixture: &str) -> PathBuf {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository root");
    let source = repo.join("fixtures/design").join(fixture);
    let crate_name = std::fs::read_to_string(source.join("Cargo.toml"))
        .expect("the fixture crate")
        .lines()
        .find_map(|line| line.strip_prefix("name = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("a package name")
        .to_owned();
    let package = format!(
        "{}_wave11_{}",
        crate_name.replace('-', "_"),
        tag.replace('-', "_")
    );
    let dir = std::env::temp_dir().join(format!("cadio-w11-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src/bin")).expect("a project tree");
    let manifest = std::fs::read_to_string(source.join("Cargo.toml"))
        .expect("the fixture crate")
        .replacen(
            &format!("name = \"{crate_name}\""),
            &format!("name = \"{package}\""),
            1,
        )
        .replace(
            "../../../crates/cadio-design",
            &repo.join("crates/cadio-design").display().to_string(),
        )
        .replace(
            "../../../crates/cadio-model",
            &repo.join("crates/cadio-model").display().to_string(),
        );
    std::fs::write(dir.join("Cargo.toml"), manifest).expect("a crate");
    let workspace_lock = repo.join("Cargo.lock");
    if workspace_lock.is_file() {
        let _ = std::fs::copy(&workspace_lock, dir.join("Cargo.lock"));
    }
    let bin = format!("design-w11-{}", tag.replace('_', "-"));
    let project = std::fs::read_to_string(source.join("Cadio.toml"))
        .expect("a project file")
        .replace("--bin design", &format!("--bin {bin}"));
    std::fs::write(dir.join("Cadio.toml"), project).expect("a project file");
    std::fs::copy(source.join("src/lib.rs"), dir.join("src/lib.rs")).expect("a source");
    let builder = std::fs::read_to_string(source.join("src/bin/design.rs"))
        .expect("the fixture builder")
        .replace(
            &format!("{}::", crate_name.replace('-', "_")),
            &format!("{package}::"),
        );
    std::fs::write(dir.join(format!("src/bin/{bin}.rs")), builder).expect("a builder");
    dir
}

fn loop_design_project(tag: &str) -> PathBuf {
    let dir = fixture_copy_of(tag, "product");
    let lib = std::fs::read_to_string(dir.join("src/lib.rs")).expect("read product lib.rs");
    let updated = lib.replacen(
        "pub fn pair() -> Result<Assembly, String> {\n    Assembly::new(\"pair\")\n        .place(\"lid\", Placement::at(mm(-60.0), mm(0.0), mm(26.0)), 1)?\n        .place(\"lid\", Placement::at(mm(60.0), mm(0.0), mm(26.0)), 1)\n}",
        "pub fn pair() -> Result<Assembly, String> {\n    let mut asm = Assembly::new(\"pair\");\n    for x in [-60.0, 60.0] {\n        asm = asm.place(\"lid\", Placement::at(mm(x), mm(0.0), mm(26.0)), 1)?;\n    }\n    Ok(asm)\n}",
        1,
    );
    assert_ne!(updated, lib, "failed to patch product::pair with for loop");
    std::fs::write(dir.join("src/lib.rs"), updated).expect("write loop lib.rs");
    dir
}

fn temp_agent_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cadio-w11-agent-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn pump_socket_call(
    cx: &mut gpui_kit::VisualTestContext,
    socket: &std::path::Path,
    token: &str,
    id: &str,
    params: Value,
    if_revision: Option<u64>,
) -> agent::Response {
    let socket = socket.to_path_buf();
    let req = Request {
        id: id.to_owned(),
        params,
        token: token.to_owned(),
        if_revision,
        allow_paths: Vec::new(),
    };
    let handle = std::thread::spawn(move || agent::channel::call(&socket, &req));
    while !handle.is_finished() {
        frame(cx);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    frame(cx);
    handle.join().expect("client join").expect("socket answer")
}

fn rgb_close_linear(lhs: [f32; 4], rhs: gpui_kit::Rgba) -> bool {
    let target = cadio_app::gpu::linear(rhs.r, rhs.g, rhs.b, 1.0);
    let dr = (lhs[0] - target[0]).abs();
    let dg = (lhs[1] - target[1]).abs();
    let db = (lhs[2] - target[2]).abs();
    dr < 0.05 && dg < 0.05 && db < 0.05
}

fn rgb_close_srgb(lhs: gpui_kit::Rgba, rhs: gpui_kit::Rgba) -> bool {
    let dr = (lhs.r - rhs.r).abs();
    let dg = (lhs.g - rhs.g).abs();
    let db = (lhs.b - rhs.b).abs();
    dr < 0.05 && dg < 0.05 && db < 0.05
}

fn count_channel_dominant_pixels(pixels: &[u8], channel: usize) -> usize {
    let mut hits = 0usize;
    for px in pixels.as_chunks::<4>().0 {
        let r = px[2] as i32;
        let g = px[1] as i32;
        let b = px[0] as i32;
        let a = px[3];
        if a == 0 {
            continue;
        }
        let dominant = match channel {
            0 => r > g + 30 && r > b + 30 && r > 90,
            1 => g > r + 25 && g > b + 20 && g > 90,
            _ => r > b + 40 && g > b + 20 && r > 100 && g > 80,
        };
        if dominant {
            hits += 1;
        }
    }
    hits
}

/// OpenSpec 3.1 (Source Link & Hover):
/// - `ui.set_text { text }` sets `text_buffer` properly; selecting a far body scrolls `text_pane`
///   to `source:line:{n}`; `ui.source_hover { line }` and pointer hover preselect/highlight owning
///   bodies non-mutatingly.
/// - Design project (`flange`) face picks resolve boolean operand ownership (`flange/plate`) via
///   `Session::face_owner` and highlight `design:line:{n}` + `source:line:{n}` when `!text_open`;
///   `for`-loop `loop_line` (`source.rs`) highlights and hovers all generated loop instances.
#[gpui_kit::test]
fn wave11_viewport_source_bidirectional_link_scroll_boolean_face_and_hover_highlight(
    app_cx: &mut TestAppContext,
) {
    let (view, cx) = shell_with_scale(app_cx, None);

    let mut program = String::from("# cadio-document 2\n! id d\n! name test\n! units mm\n");
    for idx in 1..=32 {
        program.push_str(&format!(
            "+ r{idx} doc.create_body {{\"width\":10.0,\"height\":10.0,\"below\":5.0,\"above\":5.0,\"name\":\"b{idx}\"}} -> {{\"created\":[\"f{idx}\"]}}\n"
        ));
    }
    call(cx, &view, "ui.set_text", json!({ "text": program })).expect("set_text accepted");
    let snap = cx.update(|_, cx| view.read(cx).ui_snapshot(cx));
    assert!(snap.text_open);
    assert!(snap.text_source.contains("\"b32\""));

    call(cx, &view, "doc.load_text", json!({})).expect("load_text succeeds");
    let canonical_text = cx.update(|_, cx| view.read(cx).ui_snapshot(cx).text_source);
    let f1_line = line_number_containing(&canonical_text, "\"b1\"");
    let f30_line = line_number_containing(&canonical_text, "\"b30\"");

    call(
        cx,
        &view,
        "select.entity",
        json!({ "entity": "f30", "additive": false }),
    )
    .expect("select f30");

    // Pump an extra frame so ScrollHandle scrolls target line into viewport.
    frame(cx);
    let line30 = find_handle(cx, &format!("source:line:{f30_line}"));
    let line_f1 = find_handle(cx, &format!("source:line:{f1_line}"));
    assert!(
        line30.y >= 0.0 && line30.y < 900.0 && line30.height > 0.0,
        "expected off-screen line {f30_line} to scroll into text_pane viewport, got {line30:?}"
    );
    assert!(line_f1.height > 0.0);

    // Non-mutating source hover (`ui.source_hover { line: f1_line }` -> `f1`).
    let rev_before = cx.update(|_, cx| view.read(cx).session().revision());
    let undo_before = cx.update(|_, cx| view.read(cx).session().undo_depth());
    let picks_before: Vec<Pick> =
        cx.update(|_, cx| view.read(cx).session().view().selection().picks().to_vec());

    let hovered =
        call(cx, &view, "ui.source_hover", json!({ "line": f1_line })).expect("source_hover");
    assert_eq!(hovered["entities"], json!(["f1"]));

    let (rev_after, undo_after, picks_after, hl_hover) = cx.update(|_, cx| {
        let shell = view.read(cx);
        (
            shell.session().revision(),
            shell.session().undo_depth(),
            shell.session().view().selection().picks().to_vec(),
            shell.viewport_highlights(),
        )
    });
    assert_eq!(rev_after, rev_before);
    assert_eq!(undo_after, undo_before);
    assert_eq!(picks_after, picks_before);
    assert!(
        hl_hover.iter().any(|h| h.kind == HighlightKind::Entity),
        "expected source hover highlight on b1, got {hl_hover:?}"
    );

    // Clear source hover.
    call(cx, &view, "ui.source_hover", json!({})).expect("clear source_hover");

    // Verify boolean operand face link on `flange` fixture (`flange/drilled` face owned by `flange/plate`).
    let flange_dir = fixture_copy_of("link", "flange");
    let (flange_view, flange_cx) = shell_with_scale(app_cx, None);
    call(
        flange_cx,
        &flange_view,
        "design.open",
        json!({ "path": flange_dir.to_string_lossy(), "trust_builder": true }),
    )
    .expect("open flange design");
    let text_open_now = flange_cx.update(|_, cx| flange_view.read(cx).ui_snapshot(cx).text_open);
    if text_open_now {
        call(flange_cx, &flange_view, "ui.toggle_text", json!({})).expect("close text");
    }

    let plate_face_idx = flange_cx
        .update(|_, cx| {
            let sess = flange_view.read(cx).session();
            (0..20usize).find(|&idx| {
                sess.face_owner("flange/drilled", idx).as_deref() == Some("flange/plate")
            })
        })
        .expect("plate operand face on flange/drilled");
    call(
        flange_cx,
        &flange_view,
        "select.face",
        json!({ "entity": "flange/drilled", "index": plate_face_idx, "additive": false }),
    )
    .expect("select boolean operand face");
    frame(flange_cx);

    assert!(has_handle(flange_cx, "design:line:49"));
    assert!(has_handle(flange_cx, "source:line:49"));

    let line49_pos = centre(&find_handle(flange_cx, "source:line:49"));
    flange_cx.simulate_mouse_move(line49_pos, None, Modifiers::default());
    frame(flange_cx);
    let rev_flange = flange_cx.update(|_, cx| flange_view.read(cx).session().revision());
    call(
        flange_cx,
        &flange_view,
        "ui.source_hover",
        json!({ "line": 49 }),
    )
    .expect("hover flange plate statement");
    let rev_flange_after = flange_cx.update(|_, cx| flange_view.read(cx).session().revision());
    assert_eq!(rev_flange_after, rev_flange);
    let _ = std::fs::remove_dir_all(&flange_dir);

    // Verify `for`-loop `loop_line` linking in `design_pane` (`pair` assembly placing `lid` twice).
    let loop_dir = loop_design_project("forloop");
    let loop_src = std::fs::read_to_string(loop_dir.join("src/lib.rs")).unwrap();
    let for_line = line_number_containing(&loop_src, "for x in [-60.0, 60.0]");
    let (loop_view, loop_cx) = shell_with_scale(app_cx, None);
    call(
        loop_cx,
        &loop_view,
        "design.open",
        json!({ "path": loop_dir.to_string_lossy(), "trust_builder": true }),
    )
    .expect("open loop design");
    let loop_entity = loop_cx
        .update(|_, cx| {
            loop_view
                .read(cx)
                .session()
                .features()
                .iter()
                .find(|f| f.id.contains("pair/lid#2"))
                .map(|f| f.id.clone())
        })
        .expect("loop occurrence present");
    call(
        loop_cx,
        &loop_view,
        "select.entity",
        json!({ "entity": loop_entity, "additive": false }),
    )
    .expect("select loop instance");
    frame(loop_cx);
    assert!(has_handle(loop_cx, &format!("design:line:{for_line}")));
    let loop_hover = call(
        loop_cx,
        &loop_view,
        "ui.source_hover",
        json!({ "line": for_line }),
    )
    .expect("hover loop_line");
    let entities = loop_hover["entities"].as_array().expect("entities array");
    assert!(
        entities
            .iter()
            .any(|v| v.as_str().is_some_and(|s| s.contains("pair/lid#1")))
            && entities
                .iter()
                .any(|v| v.as_str().is_some_and(|s| s.contains("pair/lid#2"))),
        "expected loop line hover to match both loop instances, got {entities:?}"
    );
    let _ = std::fs::remove_dir_all(&loop_dir);
}

/// OpenSpec 3.1 (Live Non-Mutating Parameter Preview, Single-Step Undo Commit, Refusal & Escape Revert):
/// - Dragging/scrubbing `source:literal:{n}:{nth}` updates preview scene without changing
///   `Session::revision()`, `Session::undo_depth()`, or `Session::is_dirty()`.
/// - `ui.source_scrub_cancel` / `Escape` restores exact `original_buffer` with zero mutation.
/// - `commit: true` commits in ONE `doc.load_text` undo step so `doc.undo` restores solids and text.
/// - Invalid literal values render `source:preview_status` and red `Tokens::axis_x` conflict highlights.
#[gpui_kit::test]
fn wave11_live_source_literal_scrub_preview_commit_cancel_and_refusal(app_cx: &mut TestAppContext) {
    let (view, cx) = shell_with_scale(app_cx, None);
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "name": "blk", "width": 20.0, "height": 20.0, "below": 5.0, "above": 10.0 }),
    )
    .expect("create blk");
    call(cx, &view, "ui.toggle_text", json!({})).expect("open text pane");

    let orig_text = cx.update(|_, cx| view.read(cx).ui_snapshot(cx).text_source);
    let blk_line = line_number_containing(&orig_text, "doc.create_body");
    let initial_lit_handle = find_handle(cx, &format!("source:literal:{blk_line}:0"));
    assert!(initial_lit_handle.width > 0.0);
    let rev0 = cx.update(|_, cx| view.read(cx).session().revision());
    let undo0 = cx.update(|_, cx| view.read(cx).session().undo_depth());

    // Live non-mutating scrub preview (first numeric param -> 42.0).
    let scrub = call(
        cx,
        &view,
        "ui.source_scrub",
        json!({ "line": blk_line, "nth": 0, "value": 42.0, "commit": false }),
    )
    .expect("live source scrub");
    assert_eq!(scrub["active"], json!(true));
    assert_eq!(scrub["committed"], json!(false));

    let (rev1, undo1, preview_hls) = cx.update(|_, cx| {
        let shell = view.read(cx);
        let _ = shell.frame(Viewport::new(800.0, 600.0)).expect("frame");
        (
            shell.session().revision(),
            shell.session().undo_depth(),
            shell.viewport_highlights(),
        )
    });
    assert_eq!(rev1, rev0, "live scrub preview MUST NOT mutate revision");
    assert_eq!(undo1, undo0, "live scrub preview MUST NOT push undo");
    assert!(
        !preview_hls.is_empty(),
        "expected preview highlights: {preview_hls:?}"
    );

    // Invalid value -> red `Tokens::axis_x` conflict highlight + `source:preview_status`.
    let _ = call(
        cx,
        &view,
        "ui.source_scrub",
        json!({ "line": blk_line, "nth": 0, "value": -5.0, "commit": false }),
    )
    .expect("invalid preview enters refused state");
    assert!(has_handle(cx, "source:preview_status"));
    let red = cadio_app::theme::tokens(true).axis_x;
    let red_hl = cx.update(|_, cx| {
        view.read(cx)
            .viewport_highlights()
            .into_iter()
            .any(|h| rgb_close_linear(h.rgba, red))
    });
    assert!(
        red_hl,
        "refused scrub should highlight conflicts in Tokens::axis_x"
    );

    // Cancel via `ui.escape` restores exact original buffer with zero mutation.
    call(cx, &view, "ui.escape", json!({})).expect("escape cancels source edit");
    let text_after_esc = cx.update(|_, cx| view.read(cx).ui_snapshot(cx).text_source);
    assert_eq!(text_after_esc, orig_text);
    assert_eq!(cx.update(|_, cx| view.read(cx).session().revision()), rev0);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().undo_depth()),
        undo0
    );

    // Interactive pointer drag on `source:literal:{blk_line}:0` -> rightwards drag -> release commits.
    let lit_handle = find_handle(cx, &format!("source:literal:{blk_line}:0"));
    assert!(lit_handle.width > 0.0 && lit_handle.height > 0.0);
    let start = centre(&lit_handle);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        gpui_kit::point(start.x + gpui_kit::px(36.0), start.y),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().revision()),
        rev0,
        "mid-drag scrub MUST NOT mutate revision"
    );
    cx.simulate_mouse_up(
        gpui_kit::point(start.x + gpui_kit::px(36.0), start.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    frame(cx);
    let rev_committed = cx.update(|_, cx| view.read(cx).session().revision());
    let undo_committed = cx.update(|_, cx| view.read(cx).session().undo_depth());
    assert!(rev_committed > rev0, "release after drag must commit edit");
    assert_eq!(
        undo_committed,
        undo0 + 1,
        "scrub commit must record exactly ONE undo step"
    );
    let committed_text = cx.update(|_, cx| view.read(cx).ui_snapshot(cx).text_source);
    assert_ne!(committed_text, orig_text);

    // Single `doc.undo` restores both pre-scrub solid AND pre-scrub text.
    call(cx, &view, "doc.undo", json!({})).expect("undo scrub commit");
    let undone_text = cx.update(|_, cx| view.read(cx).ui_snapshot(cx).text_source);
    assert_eq!(undone_text, orig_text);
}

/// OpenSpec 4.1 (Reviewable Agent Patch 3D Diff Workbench):
/// - `doc.patch { path }` is non-mutating and displays green (`Tokens::ok`) added, red
///   (`Tokens::axis_x`) dashed wireframe/wash removed, and amber (`Tokens::warning`) modified bodies
///   across both GPU highlights/frames and CPU `patch_diff_overlays`.
/// - `diff_pane` surfaces `diff:patch_delta_{volume,faces,edges}`, `diff:added:*`, `diff:removed:*`,
///   `diff:row:{id}:{param}`, `diff:patch_drift`, and floating `patch:bar`.
/// - Post-patch mutation disables Accept and refuses `ui.patch_accept`.
/// - `patch:reject` / `Escape` cancel with zero mutation (`revision`, `undo_depth`, `Selection::picks()`).
/// - Clean `patch:accept` applies patch via `doc.apply_patch` as ONE undoable step.
#[gpui_kit::test]
fn wave11_patch_review_3d_diff_gpu_cpu_parity_drift_accept_reject_escape(
    app_cx: &mut TestAppContext,
) {
    let (view, cx) = shell_with_scale(app_cx, None);
    let stay_id = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "name": "stay", "width": 10.0, "height": 10.0, "below": 5.0, "above": 10.0 }),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let keep_mod_id = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "name": "keep_mod", "width": 20.0, "height": 20.0, "below": 5.0, "above": 10.0 }),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let gone_id = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "name": "gone", "width": 14.0, "height": 14.0, "below": 5.0, "above": 14.0 }),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        cx,
        &view,
        "select.entity",
        json!({ "entity": &stay_id, "additive": false }),
    )
    .unwrap();

    let text_before_patch = cx.update(|_, cx| save(view.read(cx).session()).to_text());

    // Build proposed patch authentically from `text_before_patch`:
    // keep `stay_id`, modify `keep_mod_id` record width 20 -> 36, suppress `gone_id`, add `fresh`.
    let mut patch_lines = Vec::new();
    for raw in text_before_patch.lines() {
        if raw.contains(&format!("\"{keep_mod_id}\"")) {
            patch_lines.push(raw.replace("\"width\":20.0", "\"width\":36.0"));
        } else {
            patch_lines.push(raw.to_owned());
        }
    }
    patch_lines.push(format!(
        "+ h_del doc.set_suppressed {{\"id\":\"{gone_id}\",\"suppressed\":true}} -> {{\"target\":[\"{gone_id}\"]}}"
    ));
    patch_lines.push(
        "+ h_fresh doc.create_body {\"above\":18.0,\"below\":5.0,\"height\":12.0,\"name\":\"fresh\",\"width\":12.0}".to_owned(),
    );
    let patch_text = format!("{}\n", patch_lines.join("\n"));
    let fresh_id = {
        let reg = Registry::new(builtin());
        let doc = Document::parse(&patch_text).expect("parse patch doc");
        let scratch = replay(&reg, &doc).expect("replay patch");
        scratch
            .features()
            .iter()
            .find(|f| f.name == "fresh")
            .expect("fresh feature in replayed patch")
            .id
            .clone()
    };
    let patch_path =
        std::env::temp_dir().join(format!("cadio-w11-patch-{}.cadio", std::process::id()));
    std::fs::write(&patch_path, &patch_text).expect("write patch file");

    let rev0 = cx.update(|_, cx| view.read(cx).session().revision());
    let undo0 = cx.update(|_, cx| view.read(cx).session().undo_depth());
    let picks0 = cx.update(|_, cx| view.read(cx).session().view().selection().picks().to_vec());

    call(
        cx,
        &view,
        "doc.patch",
        json!({ "path": patch_path.to_string_lossy() }),
    )
    .expect("doc.patch review succeeds");

    // Non-mutating check.
    assert_eq!(cx.update(|_, cx| view.read(cx).session().revision()), rev0);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().undo_depth()),
        undo0
    );
    assert!(cx.update(|_, cx| view.read(cx).ui_snapshot(cx).diff_open));

    // Check handles in `diff_pane` and `patch:bar`.
    let added_handle = format!("diff:added:{fresh_id}");
    let removed_handle = format!("diff:removed:{gone_id}");
    let modified_row = format!("diff:row:{keep_mod_id}:width");
    for handle_name in [
        "patch:bar",
        "patch:accept",
        "patch:reject",
        "diff:patch_delta_volume",
        "diff:patch_delta_faces",
        "diff:patch_delta_edges",
        added_handle.as_str(),
        removed_handle.as_str(),
        modified_row.as_str(),
        "diff:patch_accept",
        "diff:patch_reject",
    ] {
        assert!(
            has_handle(cx, handle_name),
            "missing handle `{handle_name}`"
        );
    }
    assert!(find_handle(cx, "patch:accept").enabled);
    assert!(find_handle(cx, "diff:patch_accept").enabled);

    // GPU + CPU highlight parity checks: ok (green), axis_x (red), warning (amber).
    let t = cadio_app::theme::tokens(true);
    let viewport = Viewport::new(800.0, 600.0);
    let (gpu_hls, cpu_overlays, gpu_pixels_opt) = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            shell.report_viewport(viewport);
            (
                shell.viewport_highlights(),
                shell.cpu_diff_overlay_summary(viewport),
                shell.gpu_frame(),
            )
        })
    });
    assert!(gpu_hls.iter().any(|h| rgb_close_linear(h.rgba, t.ok)));
    assert!(gpu_hls.iter().any(|h| rgb_close_linear(h.rgba, t.axis_x)));
    assert!(gpu_hls.iter().any(|h| rgb_close_linear(h.rgba, t.warning)));

    assert!(
        cpu_overlays
            .iter()
            .any(|&(dashed, c, _)| !dashed && rgb_close_srgb(c, t.ok))
    );
    assert!(
        cpu_overlays
            .iter()
            .any(|&(dashed, c, segs)| dashed && segs > 0 && rgb_close_srgb(c, t.axis_x))
    );
    assert!(
        cpu_overlays
            .iter()
            .any(|&(dashed, c, _)| !dashed && rgb_close_srgb(c, t.warning))
    );

    if let Some((pixels, _)) = gpu_pixels_opt {
        assert!(count_channel_dominant_pixels(&pixels, 0) > 10);
        assert!(count_channel_dominant_pixels(&pixels, 1) > 10);
    }

    // Reject via Escape -> zero mutation (`revision`, `undo_depth`, and `Selection::picks()` unchanged).
    call(cx, &view, "ui.escape", json!({})).expect("escape rejects patch review");
    assert!(!has_handle(cx, "patch:bar"));
    assert_eq!(cx.update(|_, cx| view.read(cx).session().revision()), rev0);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().undo_depth()),
        undo0
    );
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().selection().picks().to_vec()),
        picks0
    );

    // Re-open `doc.patch`, test `patch:reject` also clears cleanly with zero mutation.
    call(
        cx,
        &view,
        "doc.patch",
        json!({ "path": patch_path.to_string_lossy() }),
    )
    .unwrap();
    press(cx, &view, "patch:reject").expect("press patch:reject");
    assert!(!has_handle(cx, "patch:bar"));
    assert_eq!(cx.update(|_, cx| view.read(cx).session().revision()), rev0);
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().view().selection().picks().to_vec()),
        picks0
    );

    // Re-open `doc.patch`, then mutate open doc -> drift surfaces & Accept is disabled + refused.
    call(
        cx,
        &view,
        "doc.patch",
        json!({ "path": patch_path.to_string_lossy() }),
    )
    .unwrap();
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "name": "drift_box", "width": 5.0, "height": 5.0, "below": 5.0, "above": 5.0 }),
    )
    .unwrap();
    assert!(has_handle(cx, "diff:patch_drift"));
    let drift = find_handle(cx, "diff:patch_drift");
    let delta_vol = find_handle(cx, "diff:patch_delta_volume");
    assert!(
        drift.y + drift.height <= delta_vol.y,
        "diff:patch_drift must not overlap diff:patch_delta_volume: drift={drift:?} delta_vol={delta_vol:?}"
    );
    assert!(!find_handle(cx, "patch:accept").enabled);
    assert!(!find_handle(cx, "diff:patch_accept").enabled);
    let refused_accept = call(cx, &view, "ui.patch_accept", json!({}))
        .expect_err("drifted patch MUST refuse accept");
    assert_eq!(refused_accept["kind"], json!("refused"));
    assert!(
        has_handle(cx, "patch:bar"),
        "drifted refusal keeps review open"
    );
    press(cx, &view, "diff:patch_reject").expect("dismiss drifted review");
    call(cx, &view, "doc.undo", json!({})).expect("undo drift_box");

    // Clean review + Accept via `patch:accept` applies patch in ONE undoable step!
    call(
        cx,
        &view,
        "doc.patch",
        json!({ "path": patch_path.to_string_lossy() }),
    )
    .unwrap();
    let undo_before_accept = cx.update(|_, cx| view.read(cx).session().undo_depth());
    press(cx, &view, "patch:accept").expect("accept clean patch");
    assert!(!has_handle(cx, "patch:bar"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().undo_depth()),
        undo_before_accept + 1,
        "patch accept must add exactly ONE undo step"
    );
    let feature_ids: Vec<(String, bool)> = cx.update(|_, cx| {
        view.read(cx)
            .session()
            .features()
            .iter()
            .map(|f| (f.id.clone(), f.suppressed))
            .collect()
    });
    assert!(
        feature_ids.iter().any(|(id, sup)| id == &fresh_id && !sup),
        "expected {fresh_id} active: {feature_ids:?}"
    );
    assert!(
        !feature_ids.iter().any(|(id, sup)| id == &gone_id && !sup),
        "`{gone_id}` should be gone or suppressed: {feature_ids:?}"
    );

    // Undo restores pre-patch bodies AND Document Program text.
    call(cx, &view, "doc.undo", json!({})).expect("undo applied patch");
    let text_after_undo = cx.update(|_, cx| save(view.read(cx).session()).to_text());
    assert_eq!(text_after_undo, text_before_patch);
    let _ = std::fs::remove_file(&patch_path);
}

/// OpenSpec 5.1 (Interactive Agent Journal Timeline):
/// - Records read-only queries, mutations, and refused agent socket calls.
/// - Filters (`agent:filter:all`, `agent:filter:mutations`, `agent:filter:refused`), `agent:locate`
///   (`Entry::locate_target()`), and guarded `agent:undo` reverting only the latest reversible
///   un-superseded mutation while disabling & refusing out-of-order undo cleanly.
#[gpui_kit::test]
fn wave11_agent_journal_timeline_filters_locate_and_guarded_undo(app_cx: &mut TestAppContext) {
    let agent_dir = temp_agent_dir("timeline");
    let (view, cx) = shell_with_scale(app_cx, Some(agent_dir.clone()));

    call(cx, &view, "agent.listen", json!({})).expect("listen");
    let socket = agent_dir.join("agent.sock");
    for _ in 0..100 {
        frame(cx);
        if agent::channel::listening(&socket) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let token = std::fs::read_to_string(agent_dir.join("agent.token"))
        .expect("token")
        .trim()
        .to_owned();

    // 1. Read-only query (seq 1).
    let r1 = pump_socket_call(cx, &socket, &token, "agent.status", json!({}), None);
    assert!(r1.ok, "r1 failed: {r1:?}");
    // 2. Mutation A: box (seq 2, rev 0 -> 1).
    let r2 = pump_socket_call(
        cx,
        &socket,
        &token,
        "doc.create_body",
        json!({ "name": "agent_box", "width": 20.0, "height": 20.0, "below": 5.0, "above": 10.0 }),
        None,
    );
    assert!(r2.ok, "r2 failed: {r2:?}");
    let box_id = r2.result.unwrap()["id"].as_str().unwrap().to_owned();
    // 3. Mutation B: cylinder without explicit id -> `Entry::created` (seq 3, rev 1 -> 2).
    let r3 = pump_socket_call(
        cx,
        &socket,
        &token,
        "doc.create_cylinder",
        json!({ "radius": 6.0, "height": 15.0 }),
        None,
    );
    assert!(r3.ok, "r3 failed: {r3:?}");
    let created_cyl = r3.result.unwrap()["id"].as_str().unwrap().to_owned();
    // 4. Refused call (seq 4).
    let r4 = pump_socket_call(
        cx,
        &socket,
        &token,
        "doc.fillet",
        json!({ "id": &box_id, "radius": 50.0 }),
        None,
    );
    assert!(!r4.ok);

    call(cx, &view, "ui.toggle_agent", json!({})).expect("open agent pane");

    // All filter shows all 4 rows (`0..4`, newest-first: 0=refused r4, 1=cyl r3, 2=box r2, 3=status r1).
    assert!(has_handle(cx, "agent:filter:all"));
    assert!(has_handle(cx, "agent:filter:mutations"));
    assert!(has_handle(cx, "agent:filter:refused"));
    for idx in 0..4 {
        assert!(has_handle(cx, &format!("agent:row:{idx}")));
    }

    // Mutations filter keeps rows 1 (cyl) and 2 (box), hides 0 (refused) and 3 (status).
    press(cx, &view, "agent:filter:mutations").expect("filter mutations");
    assert!(!has_handle(cx, "agent:row:0"));
    assert!(has_handle(cx, "agent:row:1"));
    assert!(has_handle(cx, "agent:row:2"));
    assert!(!has_handle(cx, "agent:row:3"));

    // Refused filter shows only 0 (refused r4).
    press(cx, &view, "agent:filter:refused").expect("filter refused");
    assert!(has_handle(cx, "agent:row:0"));
    assert!(!has_handle(cx, "agent:row:1"));
    assert!(!has_handle(cx, "agent:row:2"));

    // Restore All filter.
    press(cx, &view, "agent:filter:all").expect("filter all");

    // Locate entry 1 (created cylinder via `Entry::locate_target()`) selects + zooms without mutation.
    let rev_before_locate = cx.update(|_, cx| view.read(cx).session().revision());
    press(cx, &view, "agent:locate:1").expect("locate created cylinder");
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().revision()),
        rev_before_locate
    );
    let selected = cx.update(|_, cx| view.read(cx).session().selected_feature_ids());
    assert_eq!(selected, vec![created_cyl.clone()]);

    // Guarded Undo: earlier mutation A (`agent:undo:2`, seq 2) is DISABLED; latest (`agent:undo:1`, seq 3) is ENABLED.
    assert!(!find_handle(cx, "agent:undo:2").enabled);
    assert!(find_handle(cx, "agent:undo:1").enabled);

    // Attempting out-of-order `ui.agent_undo { sequence: 2 }` MUST refuse cleanly!
    let ooo = call(cx, &view, "ui.agent_undo", json!({ "sequence": 2 }))
        .expect_err("out-of-order undo refuses");
    assert_eq!(ooo["kind"], json!("refused"));
    assert!(cx.update(|_, cx| {
        view.read(cx)
            .session()
            .features()
            .iter()
            .any(|f| f.id == created_cyl)
    }));

    // Undo latest mutation B via button (`agent:undo:1`) reverts cylinder cleanly and disables itself!
    press(cx, &view, "agent:undo:1").expect("undo latest agent mutation");
    assert!(!cx.update(|_, cx| {
        view.read(cx)
            .session()
            .features()
            .iter()
            .any(|f| f.id == created_cyl)
    }));
    assert!(!find_handle(cx, "agent:undo:1").enabled);
    let double_undo = call(cx, &view, "ui.agent_undo", json!({ "sequence": 3 }))
        .expect_err("cannot double undo agent entry");
    assert_eq!(double_undo["kind"], json!("refused"));

    // Locate on hidden target refuses clearly.
    call(
        cx,
        &view,
        "doc.set_hidden",
        json!({ "id": &box_id, "hidden": true }),
    )
    .expect("hide box");
    let hidden_locate = call(cx, &view, "ui.agent_locate", json!({ "target": &box_id }))
        .expect_err("locate hidden target must refuse");
    assert_eq!(hidden_locate["kind"], json!("refused"));
    call(cx, &view, "doc.undo", json!({})).expect("undo hide");

    // After a human edit (`doc.create_body`), earlier mutation A stays superseded & refused.
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "name": "human_box", "width": 5.0, "height": 5.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("human edit");
    assert!(!find_handle(cx, "agent:undo:2").enabled);
    let superseded = call(cx, &view, "ui.agent_undo", json!({ "sequence": 2 }))
        .expect_err("superseded mutation refuses undo");
    assert_eq!(superseded["kind"], json!("refused"));

    call(cx, &view, "agent.close", json!({})).ok();
    let _ = std::fs::remove_dir_all(&agent_dir);
}

/// OpenSpec 5.1 (Structured P5 Refusal Fallback Cards + Wave 2 `panel:refusal` Invariants):
/// - Numeric refusal (`doc.fillet` oversized radius) surfaces `outcome:refusal_card` + `panel:refusal`
///   with command/entity chips, `"Open in Task Card"`, `"Reduce parameter 50%"`, `"Locate target"`,
///   and `"Dismiss"`.
/// - Multi-step `reduce_50` updates card when still refused and resolves cleanly once valid.
/// - Non-numeric/targetless refusals (`doc.delete_features`, `doc.import_step`) omit `"Reduce 50%"`
///   and omit `"Locate target"` cleanly.
/// - Socket `Decision::Refuse` (stale `if_revision`) also surfaces `outcome:refusal_card`.
#[gpui_kit::test]
fn wave11_structured_refusal_cards_and_wave2_invariant_preservation(app_cx: &mut TestAppContext) {
    let agent_dir = temp_agent_dir("refusal");
    let (view, cx) = shell_with_scale(app_cx, Some(agent_dir.clone()));

    let blk_id = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "name": "blk", "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Oversized fillet radius (12.0 > 10.0 max half-width on 20x20x10 box).
    let err = call(
        cx,
        &view,
        "doc.fillet",
        json!({ "id": &blk_id, "radius": 12.0 }),
    )
    .expect_err("oversized fillet refuses");
    assert_eq!(err["kind"], json!("refused"));

    // Preserve Wave 2 `panel:refusal` handle AND add structured `outcome:refusal_card`.
    assert!(has_handle(cx, "outcome:refusal_card"));
    assert!(has_handle(cx, "panel:refusal"));
    assert!(has_handle(cx, "outcome:refusal:command"));
    assert!(has_handle(cx, "outcome:refusal:entity"));
    assert!(has_handle(cx, "outcome:refusal:open_task"));
    assert!(has_handle(cx, "outcome:refusal:reduce_50"));
    assert!(has_handle(cx, "outcome:refusal:locate"));
    assert!(has_handle(cx, "outcome:refusal:dismiss"));
    assert!(cx.update(|_, cx| view.read(cx).panel_refusal().is_some()));

    // Locate selects `blk_id` WITHOUT dismissing refusal card.
    press(cx, &view, "outcome:refusal:locate").expect("locate target");
    assert!(has_handle(cx, "outcome:refusal_card"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().selected_feature_ids()),
        vec![blk_id.clone()]
    );

    // Open in Task Card opens pre-filled Task Card & clears refusal card cleanly.
    press(cx, &view, "outcome:refusal:open_task").expect("open in task card");
    assert!(!has_handle(cx, "outcome:refusal_card"));
    assert!(has_handle(cx, "task:commit"));
    call(cx, &view, "ui.task_cancel", json!({})).unwrap();

    // Still-refused `reduce_50` (40.0 -> 20.0 still oversized) returns applied:false & keeps card.
    call(
        cx,
        &view,
        "doc.fillet",
        json!({ "id": &blk_id, "radius": 40.0 }),
    )
    .unwrap_err();
    let still_bad = press(cx, &view, "outcome:refusal:reduce_50").expect("halve 40 -> 20");
    assert_eq!(still_bad["result"]["applied"], json!(false));
    assert!(has_handle(cx, "outcome:refusal_card"));

    // Valid `reduce_50` from 12.0 -> 6.0 resolves cleanly!
    call(
        cx,
        &view,
        "doc.fillet",
        json!({ "id": &blk_id, "radius": 12.0 }),
    )
    .unwrap_err();
    let resolved = press(cx, &view, "outcome:refusal:reduce_50").expect("halve 12 -> 6");
    assert_eq!(resolved["result"]["applied"], json!(true));
    assert!(!has_handle(cx, "outcome:refusal_card"));

    // Dismiss button (`ui.dismiss_refusal`) clears card with zero mutation.
    call(
        cx,
        &view,
        "doc.fillet",
        json!({ "id": &blk_id, "radius": 12.0 }),
    )
    .unwrap_err();
    let rev_before = cx.update(|_, cx| view.read(cx).session().revision());
    press(cx, &view, "outcome:refusal:dismiss").expect("dismiss refusal");
    assert!(!has_handle(cx, "outcome:refusal_card"));
    assert!(!has_handle(cx, "panel:refusal"));
    assert_eq!(
        cx.update(|_, cx| view.read(cx).session().revision()),
        rev_before
    );

    // Non-numeric / targetless refusal omits `reduce_50` and `locate` cleanly.
    call(cx, &view, "select.clear", json!({})).unwrap();
    call(cx, &view, "doc.delete_features", json!({})).unwrap_err();
    assert!(has_handle(cx, "outcome:refusal_card"));
    assert!(has_handle(cx, "panel:refusal"));
    assert!(has_handle(cx, "outcome:refusal:dismiss"));
    assert!(!has_handle(cx, "outcome:refusal:reduce_50"));
    assert!(!has_handle(cx, "outcome:refusal:locate"));

    // Missing STEP file refusal also omits `reduce_50` and `locate`.
    call(
        cx,
        &view,
        "doc.import_step",
        json!({ "path": "/tmp/does-not-exist-wave11.step" }),
    )
    .unwrap_err();
    assert!(has_handle(cx, "outcome:refusal_card"));
    assert!(has_handle(cx, "outcome:refusal:dismiss"));
    assert!(!has_handle(cx, "outcome:refusal:reduce_50"));
    assert!(!has_handle(cx, "outcome:refusal:locate"));
    press(cx, &view, "outcome:refusal:dismiss").unwrap();

    // Socket `Decision::Refuse` (stale `if_revision`) surfaces `outcome:refusal_card`.
    call(cx, &view, "agent.listen", json!({})).unwrap();
    let socket = agent_dir.join("agent.sock");
    for _ in 0..100 {
        frame(cx);
        if agent::channel::listening(&socket) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let token = std::fs::read_to_string(agent_dir.join("agent.token"))
        .unwrap()
        .trim()
        .to_owned();
    let stale_resp = pump_socket_call(
        cx,
        &socket,
        &token,
        "doc.create_body",
        json!({ "width": 5.0, "height": 5.0 }),
        Some(9999),
    );
    assert!(!stale_resp.ok);
    assert!(has_handle(cx, "outcome:refusal_card"));
    assert!(has_handle(cx, "panel:refusal"));

    call(cx, &view, "agent.close", json!({})).ok();
    let _ = std::fs::remove_dir_all(&agent_dir);
}

/// Wave 11 Live Visual QA Defect 2 regression:
/// A 42-line Document Program (19 bodies, `f19` at line 41) keeps `text:pane` clamped to the
/// viewport height, keeps `source:preview_status` strictly inside `text:pane`, and keeps scrubbed
/// `source:line:41` scrolled strictly inside `text:pane` above `source:preview_status`.
#[gpui_kit::test]
fn wave11_text_pane_clamps_to_viewport_and_keeps_scrubbed_line_above_preview_status(
    app_cx: &mut TestAppContext,
) {
    let (view, cx) = shell_with_scale(app_cx, None);

    let mut program = String::from("# cadio-document 2\n! id d\n! name test\n! units mm\n");
    for idx in 1..=19 {
        let create_rec = idx * 2 - 1;
        let place_rec = idx * 2;
        let x = (idx - 1) as f64 * 15.0;
        program.push_str(&format!(
            "+ r{create_rec} doc.create_body {{\"width\":10.0,\"height\":10.0,\"below\":5.0,\"above\":5.0,\"name\":\"b{idx}\"}} -> {{\"created\":[\"f{idx}\"]}}\n"
        ));
        program.push_str(&format!(
            "+ r{place_rec} doc.place {{\"id\":\"f{idx}\",\"x\":{x:.1},\"y\":0.0,\"z\":0.0,\"spin\":0.0,\"tilt\":0.0,\"roll\":0.0}} -> {{\"target\":[\"f{idx}\"]}}\n"
        ));
    }

    call(cx, &view, "ui.set_text", json!({ "text": program })).expect("set_text accepted");
    call(cx, &view, "doc.load_text", json!({})).expect("load_text succeeds");

    let canonical_text = cx.update(|_, cx| view.read(cx).ui_snapshot(cx).text_source);
    assert_eq!(canonical_text.lines().count(), 42);
    assert_eq!(line_number_containing(&canonical_text, "\"b19\""), 41);

    call(
        cx,
        &view,
        "select.entity",
        json!({ "entity": "f19", "additive": false }),
    )
    .expect("select f19");
    frame(cx);

    let scrub = call(
        cx,
        &view,
        "ui.source_scrub",
        json!({ "line": 41, "nth": 0, "value": -5.0, "commit": false }),
    )
    .expect("scrub line 41 to invalid value");
    assert_eq!(scrub["active"], json!(true));
    assert_eq!(scrub["committed"], json!(false));

    let assert_clamped_and_visible = |cx: &mut gpui_kit::VisualTestContext| {
        let viewport = find_handle(cx, "viewport");
        let text_pane = find_handle(cx, "text:pane");
        let preview = find_handle(cx, "source:preview_status");
        let line41 = find_handle(cx, "source:line:41");

        assert!(
            text_pane.height <= viewport.height + 1.0
                && text_pane.y + text_pane.height <= viewport.y + viewport.height + 1.0,
            "text:pane must clamp to viewport height: text_pane={text_pane:?} viewport={viewport:?}"
        );
        assert!(
            preview.y >= text_pane.y
                && preview.y + preview.height <= text_pane.y + text_pane.height + 1.0,
            "source:preview_status must sit strictly inside text:pane: preview={preview:?} text_pane={text_pane:?}"
        );
        assert!(
            line41.y >= text_pane.y && line41.y + line41.height <= preview.y + 1.0,
            "source:line:41 must remain visible inside text:pane above source:preview_status: line41={line41:?} preview={preview:?} text_pane={text_pane:?}"
        );
    };

    assert_clamped_and_visible(cx);
    frame(cx);
    assert_clamped_and_visible(cx);
}

/// Wave 11 Live Visual QA Defect 3 regression:
/// `outcome:refusal_card`, `panel:refusal`, and refusal warning highlights persist across
/// read-only and UI commands (`observe.handles`, `observe.document`, `ui.agent_filter`,
/// `ui.toggle_theme`, `view.fit`) and clear cleanly on `ui.dismiss_refusal`, `ui.escape`,
/// `select.clear`, and a succeeding `doc.*` mutation.
#[gpui_kit::test]
fn wave11_refusal_card_persists_across_readonly_and_ui_commands_until_cleared(
    app_cx: &mut TestAppContext,
) {
    let (view, cx) = shell_with_scale(app_cx, None);
    let blk_id = call(
        cx,
        &view,
        "doc.create_body",
        json!({ "name": "blk", "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let trigger_refusal = |cx: &mut gpui_kit::VisualTestContext| {
        call(
            cx,
            &view,
            "doc.fillet",
            json!({ "id": &blk_id, "radius": 12.0 }),
        )
        .expect_err("oversized fillet refuses");
        assert!(has_handle(cx, "outcome:refusal_card"));
        assert!(has_handle(cx, "panel:refusal"));
        assert_eq!(
            cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids()),
            vec![blk_id.clone()]
        );
    };

    trigger_refusal(cx);

    for (cmd, params) in [
        ("observe.handles", json!({})),
        ("observe.document", json!({})),
        ("ui.agent_filter", json!({ "filter": "mutations" })),
        ("ui.toggle_theme", json!({})),
        ("view.fit", json!({})),
    ] {
        call(cx, &view, cmd, params).unwrap_or_else(|e| panic!("{cmd} failed: {e:?}"));
        assert!(
            has_handle(cx, "outcome:refusal_card"),
            "`outcome:refusal_card` must persist after `{cmd}`"
        );
        assert!(
            has_handle(cx, "panel:refusal"),
            "`panel:refusal` must persist after `{cmd}`"
        );
        assert_eq!(
            cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids()),
            vec![blk_id.clone()],
            "refusal warning highlight must persist after `{cmd}`"
        );
    }

    // 1. Clear via `ui.dismiss_refusal`.
    call(cx, &view, "ui.dismiss_refusal", json!({})).expect("dismiss refusal");
    assert!(!has_handle(cx, "outcome:refusal_card"));
    assert!(!has_handle(cx, "panel:refusal"));
    assert!(cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids().is_empty()));

    // 2. Clear via `ui.escape`.
    trigger_refusal(cx);
    call(cx, &view, "ui.escape", json!({})).expect("escape clears refusal");
    assert!(!has_handle(cx, "outcome:refusal_card"));
    assert!(!has_handle(cx, "panel:refusal"));
    assert!(cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids().is_empty()));

    // 3. Clear via `select.clear`.
    trigger_refusal(cx);
    call(cx, &view, "select.clear", json!({})).expect("select.clear clears refusal");
    assert!(!has_handle(cx, "outcome:refusal_card"));
    assert!(!has_handle(cx, "panel:refusal"));
    assert!(cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids().is_empty()));

    // 4. Clear via succeeding `doc.*` mutation.
    trigger_refusal(cx);
    call(
        cx,
        &view,
        "doc.fillet",
        json!({ "id": &blk_id, "radius": 2.0 }),
    )
    .expect("valid doc.fillet clears refusal");
    assert!(!has_handle(cx, "outcome:refusal_card"));
    assert!(!has_handle(cx, "panel:refusal"));
    assert!(cx.update(|_, cx| view.read(cx).diagnostic_highlight_ids().is_empty()));
}
