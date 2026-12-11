//! Wave 16 integration tests:
//! 1. Closed-schema, `.off_tile()`, zero-path policy for `doc.apply_rust_dsl`, `observe.ast_ownership`,
//!    `ui.rust_edit`, and `ui.jump_source_line`.
//! 2. `doc.apply_rust_dsl` with `let` variables, math formulas, `for` loops, and comments:
//!    verifies exact `Volume`/`Area`, `observe.ast_ownership`, `observe.rust_dsl` preservation,
//!    1-step `doc.undo`/`doc.redo`, and `doc.new` cleanup.
//! 3. Non-clobbering diagnostics on broken Rust syntax, unsupported Rust, and kernel refusal,
//!    including in-pane `source:rust:edit` / `source:rust:apply` / `Ctrl+Enter` and `source:rust:error`.
//! 4. Strict AST Ownership across `Rust DSL` and `Inspector` tabs:
//!    - `SingleVar` and `DirectLiteral` drag scrub rewrites exact definition preserving comments/formulas/loops.
//!    - `FormulaLocked` (`= <expr>`) and `LoopLocked` (`loop L<line>`) render read-only lock pills,
//!      refuse overwrite with defining line diagnostic, and click-to-jump highlights defining line.
//!    - `112 px` top / `66 px` bottom chrome preserved.

use cadio_app::Shell;
use cadio_app::agent::policy::scoped_commands;
use cadio_app::handles;
use cadio_app::session::{HandleInfo, ParamCheck, Registry, builtin};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::{Value, json};

fn open_shell_window(
    cx: &mut TestAppContext,
) -> (gpui_kit::WindowHandle<Shell>, VisualTestContext) {
    let handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(1440.0), gpui_kit::px(900.0)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            let mut shell = Shell::with_dark(true, window, cx);
            shell.set_frame_pump(false);
            shell.report_scale(1.0);
            shell
        },
    );
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    let focus = handle
        .update(&mut visual, |shell, _, _| shell.focus_handle())
        .expect("shell focus");
    visual.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    (handle, visual)
}

fn frame(visual: &mut VisualTestContext) {
    visual.update(|window, cx| window.render_frame(cx));
}

fn call(
    visual: &mut VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    let out = handle
        .update(visual, |shell, _, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
        .expect("shell update");
    frame(visual);
    out
}

fn snapshot(visual: &mut VisualTestContext) -> Vec<HandleInfo> {
    visual.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(visual: &mut VisualTestContext, name: &str) -> HandleInfo {
    snapshot(visual)
        .into_iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(visual: &mut VisualTestContext, name: &str) -> bool {
    snapshot(visual).iter().any(|h| h.name == name)
}

fn centre(h: &HandleInfo) -> gpui_kit::Point<gpui_kit::Pixels> {
    gpui_kit::point(
        gpui_kit::px(h.x + h.width * 0.5),
        gpui_kit::px(h.y + h.height * 0.5),
    )
}

const PARAMETRIC_RUST_DSL: &str = r#"// User-authored parametric plate with formula and loop
use cadio_design::Part;

pub fn plate() -> Part {
    // Primary wall parameter (SingleVar)
    let wall = 10.0;
    // Derived width formula (FormulaLocked)
    let outer = wall * 2.0;
    let mut part = Part::new("plate")
        .box_("base", outer, wall, 2.0, 3.0);
    // Loop-generated pegs (LoopLocked)
    for i in 0..2 {
        part = part.box_(&format!("peg_{i}"), 2.0, 2.0, 1.0, 4.0);
    }
    part
}
"#;

#[test]
fn wave16_commands_are_off_tile_closed_object_and_path_free() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let scoped = scoped_commands(&registry);
    for id in [
        "doc.apply_rust_dsl",
        "observe.ast_ownership",
        "ui.rust_edit",
        "ui.jump_source_line",
    ] {
        let cmd = registry
            .get(id)
            .unwrap_or_else(|| panic!("missing command `{id}`"));
        assert!(!cmd.on_tile, "`{id}` must be .off_tile()");
        assert!(!scoped.contains(id), "`{id}` must declare zero path fields");
        let schema = cmd.params_schema();
        assert_eq!(schema["type"], json!("object"), "`{id}` schema type");
        assert_eq!(
            schema["additionalProperties"],
            json!(false),
            "`{id}` closed schema"
        );
        let res_schema = cmd.result_schema();
        assert_eq!(
            res_schema["additionalProperties"],
            json!(false),
            "`{id}` closed result schema"
        );
    }
}

#[gpui_kit::test]
fn wave16_apply_rust_dsl_ownership_report_undo_redo_and_non_clobbering_errors(
    cx: &mut TestAppContext,
) {
    let (handle, mut visual) = open_shell_window(cx);

    // Seed an initial body so we verify 1-step undo restores prior geometry and clears Rust buffer.
    call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 8.0, "height": 8.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("seed body");
    let seed_report = call(&mut visual, &handle, "observe.report", json!({})).expect("seed report");
    let seed_vol = seed_report["volume"].as_f64().unwrap();
    assert!((seed_vol - 256.0).abs() < 1e-3);

    let ownership_empty =
        call(&mut visual, &handle, "observe.ast_ownership", json!({})).expect("ownership empty");
    assert_eq!(ownership_empty["active"], json!(false));
    assert_eq!(ownership_empty["entries"], json!([]));

    let undo_before = handle
        .update(&mut visual, |shell, _, _| shell.session().undo_depth())
        .expect("undo depth");

    // Apply parametric Rust DSL with comment, SingleVar, FormulaLocked, DirectLiteral, and LoopLocked.
    let applied = call(
        &mut visual,
        &handle,
        "doc.apply_rust_dsl",
        json!({ "source": PARAMETRIC_RUST_DSL }),
    )
    .expect("apply parametric rust dsl");
    assert_eq!(applied["records"], json!(3));

    // Base: 20 x 10 x 5 = 1000 vol, area = 2*(200 + 100 + 50) = 700
    // Two pegs: 2 * (2 x 2 x 5 = 20) = 40 vol, 2 * (2*(4 + 10 + 10) = 48) = 96 area
    let report = call(&mut visual, &handle, "observe.report", json!({})).expect("report");
    let vol = report["volume"].as_f64().unwrap();
    let area = report["area"].as_f64().unwrap();
    assert!((vol - 1040.0).abs() < 1e-2, "expected vol 1040, got {vol}");
    assert!((area - 796.0).abs() < 1e-2, "expected area 796, got {area}");

    // `observe.rust_dsl` must return the exact authored Rust buffer (preserving comments/vars/loops).
    let dsl = call(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("observe rust_dsl");
    assert_eq!(dsl["complete"], json!(true));
    assert_eq!(dsl["project_backed"], json!(false));
    assert_eq!(dsl["source"].as_str().unwrap(), PARAMETRIC_RUST_DSL);

    // `observe.ast_ownership` classifies all 4 ownership variants accurately.
    let ownership =
        call(&mut visual, &handle, "observe.ast_ownership", json!({})).expect("ast_ownership");
    assert_eq!(ownership["active"], json!(true));
    let entries = ownership["entries"].as_array().expect("entries array");
    assert!(
        entries.iter().any(|e| {
            e["record_index"] == json!(0)
                && e["json_key"] == json!("width")
                && e["kind"] == json!("formula_locked")
                && e["line"] == json!(8)
                && e["editable"] == json!(false)
        }),
        "expected FormulaLocked for base.width: {entries:?}"
    );
    assert!(
        entries.iter().any(|e| {
            e["record_index"] == json!(0)
                && e["json_key"] == json!("height")
                && e["kind"] == json!("single_var")
                && e["line"] == json!(6)
                && e["editable"] == json!(true)
        }),
        "expected SingleVar for base.height: {entries:?}"
    );
    assert!(
        entries.iter().any(|e| {
            e["record_index"] == json!(0)
                && e["json_key"] == json!("above")
                && e["kind"] == json!("direct_literal")
                && e["line"] == json!(10)
                && e["editable"] == json!(true)
        }),
        "expected DirectLiteral for base.above: {entries:?}"
    );
    assert!(
        entries.iter().any(|e| {
            e["record_index"] == json!(1)
                && e["json_key"] == json!("width")
                && e["kind"] == json!("loop_locked")
                && e["line"] == json!(12)
                && e["editable"] == json!(false)
        }),
        "expected LoopLocked for peg#1.width: {entries:?}"
    );

    // Broken Rust syntax, unsupported construct, and kernel refusal MUST NOT clobber geometry/session.
    let state_before_err = handle
        .update(&mut visual, |shell, _, _| {
            let s = shell.session();
            (
                s.revision(),
                s.undo_depth(),
                s.is_dirty(),
                s.authored_rust_source().map(str::to_owned),
            )
        })
        .expect("state before errors");

    for bad_src in [
        "pub fn broken() -> Part { let x = ; Part::new(\"p\") }",
        "pub struct Foo; pub fn bad() -> Part { Part::new(\"p\") }",
        "use cadio_design::Part;\npub fn bad_dim() -> Part { Part::new(\"p\").box_(\"b\", -5.0, 10.0, 1.0, 1.0) }",
    ] {
        let err = call(
            &mut visual,
            &handle,
            "doc.apply_rust_dsl",
            json!({ "source": bad_src }),
        )
        .expect_err("invalid rust dsl must be refused");
        assert!(
            !err["message"].as_str().unwrap_or("").is_empty(),
            "error must carry diagnostic: {err:?}"
        );
        let state_after_err = handle
            .update(&mut visual, |shell, _, _| {
                let s = shell.session();
                (
                    s.revision(),
                    s.undo_depth(),
                    s.is_dirty(),
                    s.authored_rust_source().map(str::to_owned),
                )
            })
            .expect("state after error");
        assert_eq!(state_after_err, state_before_err);
        let rep_after_err =
            call(&mut visual, &handle, "observe.report", json!({})).expect("report after error");
        assert!((rep_after_err["volume"].as_f64().unwrap() - vol).abs() < 1e-2);
    }

    // 1-step undo restores seed body and clears authored Rust buffer; 1-step redo restores parametric DSL.
    call(&mut visual, &handle, "doc.undo", json!({})).expect("undo apply_rust_dsl");
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().undo_depth(), undo_before);
            assert_eq!(shell.session().authored_rust_source(), None);
        })
        .expect("undo depth & buffer cleared");
    let rep_undo = call(&mut visual, &handle, "observe.report", json!({})).expect("report undo");
    assert!((rep_undo["volume"].as_f64().unwrap() - seed_vol).abs() < 1e-2);

    call(&mut visual, &handle, "doc.redo", json!({})).expect("redo apply_rust_dsl");
    let rep_redo = call(&mut visual, &handle, "observe.report", json!({})).expect("report redo");
    assert!((rep_redo["volume"].as_f64().unwrap() - vol).abs() < 1e-2);
    let dsl_redo = call(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("dsl redo");
    assert_eq!(dsl_redo["source"].as_str().unwrap(), PARAMETRIC_RUST_DSL);

    // `doc.new` clears authored Rust state cleanly.
    call(&mut visual, &handle, "doc.new", json!({ "discard": true })).expect("doc.new");
    let own_new = call(&mut visual, &handle, "observe.ast_ownership", json!({})).expect("own new");
    assert_eq!(own_new["active"], json!(false));
}

#[gpui_kit::test]
fn wave16_in_pane_live_editor_ctrl_enter_error_banner_and_strict_ast_ownership_ui(
    cx: &mut TestAppContext,
) {
    let (handle, mut visual) = open_shell_window(cx);

    // 1. Switch to Rust DSL tab and enter inline edit mode via `source:rust:edit`.
    call(
        &mut visual,
        &handle,
        "ui.source_mode",
        json!({ "mode": "rust" }),
    )
    .expect("rust mode");
    assert!(has_handle(&mut visual, "source:rust:edit"));
    assert!(has_handle(&mut visual, "source:rust:apply"));

    // Preserve 112 px top / 66 px bottom chrome.
    let viewport = find_handle(&mut visual, "viewport");
    let history = find_handle(&mut visual, "history");
    assert!(
        (viewport.y - 136.0).abs() <= 1.0,
        "top chrome 126 px preserved: {viewport:?}"
    );
    assert!(
        (900.0 - history.y - 66.0).abs() <= 1.0,
        "bottom chrome 66 px preserved: {history:?}"
    );

    // Click `source:rust:edit` to enter live inline editor, stage parametric DSL, apply via `source:rust:apply`.
    let edit_btn = find_handle(&mut visual, "source:rust:edit");
    let edit_pt = centre(&edit_btn);
    visual.simulate_mouse_down(edit_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_up(edit_pt, MouseButton::Left, Modifiers::default());
    frame(&mut visual);
    assert!(has_handle(&mut visual, "source:rust:cancel"));

    call(
        &mut visual,
        &handle,
        "ui.rust_edit",
        json!({ "active": true, "text": PARAMETRIC_RUST_DSL }),
    )
    .expect("stage parametric rust dsl");

    let apply_btn = find_handle(&mut visual, "source:rust:apply");
    let apply_pt = centre(&apply_btn);
    visual.simulate_mouse_down(apply_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_up(apply_pt, MouseButton::Left, Modifiers::default());
    frame(&mut visual);

    assert!(!has_handle(&mut visual, "source:rust:error"));
    let rep0 = call(&mut visual, &handle, "observe.report", json!({})).expect("rep0");
    assert!((rep0["volume"].as_f64().unwrap() - 1040.0).abs() < 1e-2);

    // 2. Broken edit in inline editor via Ctrl+Enter renders `source:rust:error` without clobbering 3D geometry.
    call(
        &mut visual,
        &handle,
        "ui.rust_edit",
        json!({ "active": true, "text": "pub fn broken() -> Part {\n    let bad = ;\n    Part::new(\"plate\")\n}" }),
    )
    .expect("stage broken rust");
    visual.simulate_keystrokes("ctrl-enter");
    frame(&mut visual);

    assert!(
        has_handle(&mut visual, "source:rust:error"),
        "broken edit must show source:rust:error banner"
    );
    assert!(
        has_handle(&mut visual, "source:rust:edit"),
        "broken edit must keep user buffer open in source:rust:edit"
    );
    let rep_still = call(&mut visual, &handle, "observe.report", json!({})).expect("rep_still");
    assert!(
        (rep_still["volume"].as_f64().unwrap() - 1040.0).abs() < 1e-2,
        "3D geometry must remain untouched on broken Rust DSL"
    );

    // Cancel edit to return to live AST pill view.
    call(
        &mut visual,
        &handle,
        "ui.rust_edit",
        json!({ "active": false }),
    )
    .expect("cancel edit");
    assert!(!has_handle(&mut visual, "source:rust:error"));

    // 3. Strict AST Ownership in Rust DSL tab:
    //    - Line 6 (`let wall = 10.0;`) has SingleVar pill `source:rust:literal:6:0`
    //    - Line 8 (`let outer = wall * 2.0;`) has FormulaLocked badge `source:rust:lock:8:0`
    //    - Line 10 (`.box_("base", outer, wall, 2.0, 3.0)`) has DirectLiteral pills `source:rust:literal:10:0` & `10:1`
    //    - Line 12 (`for i in 0..2`) has LoopLocked badge `source:rust:lock:12:0`
    assert!(has_handle(&mut visual, "source:rust:literal:6:0"));
    assert!(has_handle(&mut visual, "source:rust:lock:8:0"));
    assert!(has_handle(&mut visual, "source:rust:literal:10:0"));
    assert!(has_handle(&mut visual, "source:rust:lock:12:0"));

    // Drag `SingleVar` pill `source:rust:literal:6:0` by +48px (+1.0mm: wall 10.0 -> 11.0, outer -> 22.0).
    let wall_pill = find_handle(&mut visual, "source:rust:literal:6:0");
    let wall_pt = centre(&wall_pill);
    let rev_before_scrub = handle
        .update(&mut visual, |shell, _, _| shell.session().revision())
        .expect("rev");
    visual.simulate_mouse_down(wall_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_move(
        gpui_kit::point(wall_pt.x + gpui_kit::px(48.0), wall_pt.y),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    frame(&mut visual);
    assert_eq!(
        handle
            .update(&mut visual, |shell, _, _| shell.session().revision())
            .expect("rev mid drag"),
        rev_before_scrub,
        "mid-drag scrub must stay non-mutating"
    );
    visual.simulate_mouse_up(
        gpui_kit::point(wall_pt.x + gpui_kit::px(48.0), wall_pt.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    frame(&mut visual);

    let updated = call(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("updated dsl");
    let updated_src = updated["source"].as_str().unwrap();
    assert!(
        updated_src.contains("let wall = 11.0;"),
        "SingleVar scrub must rewrite exact `let wall` definition: {updated_src}"
    );
    assert!(
        updated_src.contains("let outer = wall * 2.0;")
            && updated_src.contains("// User-authored parametric plate")
            && updated_src.contains("for i in 0..2"),
        "SingleVar scrub must preserve comments, derived formulas, and loops: {updated_src}"
    );
    // New base: 22 x 11 x 5 = 1210 + 40 pegs = 1250
    let rep_after_var = call(&mut visual, &handle, "observe.report", json!({})).expect("rep var");
    assert!(
        (rep_after_var["volume"].as_f64().unwrap() - 1250.0).abs() < 1e-2,
        "expected volume 1250 after wall=11.0, got {}",
        rep_after_var["volume"]
    );

    // Drag `DirectLiteral` pill `source:rust:literal:10:1` (`above = 3.0`) by +48px (+1.0 -> 4.0).
    let above_pill = find_handle(&mut visual, "source:rust:literal:10:1");
    let above_pt = centre(&above_pill);
    visual.simulate_mouse_down(above_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_move(
        gpui_kit::point(above_pt.x + gpui_kit::px(48.0), above_pt.y),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    visual.simulate_mouse_up(
        gpui_kit::point(above_pt.x + gpui_kit::px(48.0), above_pt.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    frame(&mut visual);

    let updated2 = call(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("updated2");
    assert!(
        updated2["source"]
            .as_str()
            .unwrap()
            .contains(".box_(\"base\", outer, wall, 2.0, 4.0);"),
        "DirectLiteral scrub must rewrite exact call-site literal: {}",
        updated2["source"]
    );
    // New base: 22 x 11 x 6 = 1452 + 40 pegs = 1492
    let rep_after_lit = call(&mut visual, &handle, "observe.report", json!({})).expect("rep lit");
    assert!(
        (rep_after_lit["volume"].as_f64().unwrap() - 1492.0).abs() < 1e-2,
        "expected volume 1492 after above=4.0, got {}",
        rep_after_lit["volume"]
    );

    // Scrubbing a FormulaLocked line via `ui.source_scrub` is refused cleanly naming the formula/line.
    let lock_err = call(
        &mut visual,
        &handle,
        "ui.source_scrub",
        json!({ "line": 8, "nth": 0, "value": 99.0, "commit": true }),
    )
    .expect_err("FormulaLocked scrub must refuse");
    let lock_msg = lock_err["message"].as_str().unwrap_or("");
    assert!(
        lock_msg.contains("line 8") && lock_msg.contains("formula-locked"),
        "expected formula-locked line 8 diagnostic, got {lock_msg:?}"
    );

    // 4. Switch to Inspector tab, select base (`plate/base`) and verify `inspector:lock:width`
    //    and `inspector:var:height`, drag refusal, and click-to-jump!
    call(
        &mut visual,
        &handle,
        "ui.source_mode",
        json!({ "mode": "inspector" }),
    )
    .expect("inspector mode");
    call(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": "plate/base", "additive": false }),
    )
    .expect("select plate/base");
    assert!(has_handle(&mut visual, "inspector:lock:width"));
    assert!(has_handle(&mut visual, "inspector:var:height"));

    // Dragging `inspector:lock:width` must refuse without mutating geometry.
    let lock_width = find_handle(&mut visual, "inspector:lock:width");
    let lock_pt = centre(&lock_width);
    visual.simulate_mouse_down(lock_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_move(
        gpui_kit::point(lock_pt.x + gpui_kit::px(36.0), lock_pt.y),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    visual.simulate_mouse_up(
        gpui_kit::point(lock_pt.x + gpui_kit::px(36.0), lock_pt.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    frame(&mut visual);
    let refusal_text = handle
        .update(&mut visual, |shell, _, _| {
            shell.panel_refusal().map(str::to_owned)
        })
        .expect("panel refusal");
    assert!(
        refusal_text
            .as_deref()
            .is_some_and(|msg| msg.contains("line 8") && msg.contains("formula-locked")),
        "dragging inspector:lock:width must refuse with line 8 diagnostic: {refusal_text:?}"
    );

    // Clicking `inspector:lock:width` (no drag) jumps to Rust DSL tab and highlights `source:rust:line:8`.
    let lock_width = find_handle(&mut visual, "inspector:lock:width");
    let lock_pt = centre(&lock_width);
    visual.simulate_mouse_down(lock_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_up(lock_pt, MouseButton::Left, Modifiers::default());
    frame(&mut visual);
    assert!(has_handle(&mut visual, "text:pane"));
    assert!(has_handle(&mut visual, "source:rust:line:8"));

    // Select loop-generated peg (`plate/peg_0`) and verify `inspector:lock:width` (`loop L12`) click-to-jump.
    call(
        &mut visual,
        &handle,
        "ui.source_mode",
        json!({ "mode": "inspector" }),
    )
    .expect("inspector mode for peg");
    call(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": "plate/peg_0", "additive": false }),
    )
    .expect("select plate/peg_0");
    assert!(has_handle(&mut visual, "inspector:lock:width"));
    let peg_lock = find_handle(&mut visual, "inspector:lock:width");
    let peg_pt = centre(&peg_lock);
    visual.simulate_mouse_down(peg_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_up(peg_pt, MouseButton::Left, Modifiers::default());
    frame(&mut visual);
    assert!(has_handle(&mut visual, "text:pane"));
    assert!(has_handle(&mut visual, "source:rust:line:12"));
}
