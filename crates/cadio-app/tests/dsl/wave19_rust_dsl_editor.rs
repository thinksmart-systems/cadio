//! Wave 19 integration tests (Task 5):
//! 1. Multi-line UTF-8 safe `rust_cursor` and `rust_anchor` selection in `source:rust:edit`.
//! 2. Full keyboard navigation & editing: `ArrowLeft/Right/Up/Down` (with desired-column memory),
//!    `Home/End`, `Shift+Arrow/Home/End`, `Backspace/Delete`, auto-indent `Enter`, `Tab` (4 spaces),
//!    `Ctrl+A/C/X/V`, typing bound/unbound keys, and `Ctrl+Enter` apply + hot reload.
//! 3. Pointer click-to-position (and Shift+click range selection) on `source:rust:line:{n}`.
//! 4. UTF-8 multibyte character safety across navigation, selection, and deletion.
//! 5. Pure `Tokens`-driven syntax highlighting (`DslTokenKind` -> `Tokens` colors in dark & light
//!    modes) while preserving `source:rust:literal:*`, `source:rust:lock:*`, and Strict AST Ownership
//!    refusals and fixed `112 px` / `66 px` chrome.

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;
use cadio_app::theme;
use cadio_design::{DslTokenKind, tokenize_rust_dsl};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    ClipboardItem, Keystroke, Modifiers, MouseButton, TestAppContext, VisualTestContext,
};
use serde_json::{Value, json};

fn open_shell_window(
    cx: &mut TestAppContext,
    dark: bool,
) -> (gpui_kit::WindowHandle<Shell>, VisualTestContext) {
    let handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(1440.0), gpui_kit::px(900.0)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            let mut shell = Shell::with_dark(dark, window, cx);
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

#[gpui_kit::test]
fn wave19_multiline_cursor_navigation_selection_and_vertical_col_memory(cx: &mut TestAppContext) {
    let (handle, mut visual) = open_shell_window(cx, true);

    let initial = "alpha_long_line\nbeta\ngamma_longer_line";
    call(
        &mut visual,
        &handle,
        "ui.rust_edit",
        json!({ "active": true, "text": initial }),
    )
    .expect("enter rust_edit");

    // Entering `ui.rust_edit` with explicit text places cursor at end of buffer with no selection.
    handle
        .update(&mut visual, |shell, _, _| {
            assert!(shell.rust_editing());
            assert_eq!(shell.rust_cursor(), initial.len());
            assert_eq!(shell.rust_anchor(), None);
            assert_eq!(shell.rust_selection(), None);
            assert_eq!(shell.rust_cursor_line_col(), (3, "gamma_longer_line".len()));
        })
        .unwrap();

    // `Home` moves to column 0 of line 3; `ArrowRight` x10 moves to col 10.
    visual.simulate_keystrokes("home");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.rust_cursor_line_col(), (3, 0));
        })
        .unwrap();

    for _ in 0..10 {
        visual.simulate_keystrokes("right");
    }
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.rust_cursor_line_col(), (3, 10));
        })
        .unwrap();

    // `ArrowUp` to shorter line 2 (`"beta"`, len 4) clamps to col 4, then `ArrowUp` to line 1
    // restores desired col 10!
    visual.simulate_keystrokes("up");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.rust_cursor_line_col(), (2, 4));
        })
        .unwrap();

    visual.simulate_keystrokes("up");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.rust_cursor_line_col(), (1, 10));
        })
        .unwrap();

    // `ArrowDown` back to line 2 keeps desired col (clamped to 4), then `End` resets to col 4,
    // `ArrowLeft` moves to col 3.
    visual.simulate_keystrokes("down left");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.rust_cursor_line_col(), (2, 3));
        })
        .unwrap();

    // `Shift+Home` selects `"bet"`, then `Shift+Down` extends selection to line 3 col 0? Wait:
    // from (2, 0) `Shift+Down` selects `"beta\n"`.
    visual.simulate_keystrokes("shift-home");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            let (s, e) = shell.rust_selection().expect("selection after shift-home");
            assert_eq!(&shell.rust_edit_buffer()[s..e], "bet");
        })
        .unwrap();

    // Pressing `ArrowRight` without Shift collapses selection to `end` and clears `rust_anchor`.
    visual.simulate_keystrokes("right");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.rust_anchor(), None);
            assert_eq!(shell.rust_cursor_line_col(), (2, 3));
        })
        .unwrap();

    // `Shift+End` selects `"a"` at end of line 2; `Shift+Left` shrinks it back to empty.
    visual.simulate_keystrokes("shift-end");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            let (s, e) = shell.rust_selection().expect("selection after shift-end");
            assert_eq!(&shell.rust_edit_buffer()[s..e], "a");
        })
        .unwrap();

    visual.simulate_keystrokes("shift-left");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.rust_selection(), None);
            assert_eq!(shell.rust_cursor_line_col(), (2, 3));
        })
        .unwrap();

    // `Shift+Up` extends selection upward to line 1 col 3.
    visual.simulate_keystrokes("shift-up");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            let (s, e) = shell.rust_selection().expect("selection after shift-up");
            assert_eq!(shell.rust_cursor_line_col(), (1, 3));
            assert_eq!(&shell.rust_edit_buffer()[s..e], "ha_long_line\nbet");
        })
        .unwrap();
}

#[gpui_kit::test]
fn wave19_editing_auto_indent_tab_backspace_delete_and_clipboard(cx: &mut TestAppContext) {
    let (handle, mut visual) = open_shell_window(cx, true);

    call(
        &mut visual,
        &handle,
        "ui.rust_edit",
        json!({
            "active": true,
            "text": "pub fn p() {\n    let x = 1.0;\n}"
        }),
    )
    .expect("enter rust_edit");

    // Position cursor at end of line 2 (`    let x = 1.0;|`).
    handle
        .update(&mut visual, |shell, _, _| {
            shell.set_rust_cursor_line_col(2, usize::MAX, false);
        })
        .unwrap();
    frame(&mut visual);

    // `Enter` preserves 4-space indentation on the new line.
    visual.simulate_keystrokes("enter");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.rust_cursor_line_col(), (3, 4));
            assert_eq!(
                shell.rust_edit_buffer(),
                "pub fn p() {\n    let x = 1.0;\n    \n}"
            );
        })
        .unwrap();

    // `Tab` inserts 4 spaces (reaches col 8), then type bound & unbound chars (`box_`), verifying
    // bound shortcut letters (`b`, `x`) insert characters instead of firing CAD commands!
    visual.simulate_keystrokes("tab b o x _");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.rust_cursor_line_col(), (3, 12));
            assert_eq!(
                shell.rust_edit_buffer(),
                "pub fn p() {\n    let x = 1.0;\n        box_\n}"
            );
        })
        .unwrap();

    // `Backspace` deletes `_`, `Delete` after `ArrowLeft` deletes `x`.
    visual.simulate_keystrokes("backspace left delete");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(
                shell.rust_edit_buffer(),
                "pub fn p() {\n    let x = 1.0;\n        bo\n}"
            );
        })
        .unwrap();

    // Select `"bo"` with `Shift+Left` x2, `Ctrl+C` copies `"bo"` to clipboard.
    visual.simulate_keystrokes("shift-left shift-left ctrl-c");
    frame(&mut visual);
    let copied = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("clipboard text after Ctrl+C");
    assert_eq!(copied, "bo");

    // `Backspace` deletes the active selection `"bo"`.
    visual.simulate_keystrokes("backspace");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(
                shell.rust_edit_buffer(),
                "pub fn p() {\n    let x = 1.0;\n        \n}"
            );
            assert_eq!(shell.rust_selection(), None);
        })
        .unwrap();

    // `Ctrl+A` selects all, `Ctrl+X` cuts the entire buffer to clipboard, `Ctrl+V` pastes it back,
    // and `Ctrl+V` again replaces selection / inserts cleanly.
    visual.simulate_keystrokes("ctrl-a ctrl-x");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.rust_edit_buffer(), "");
            assert_eq!(shell.rust_cursor(), 0);
        })
        .unwrap();
    let cut_text = visual
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("clipboard text after Ctrl+X");
    assert_eq!(cut_text, "pub fn p() {\n    let x = 1.0;\n        \n}");

    // Seed clipboard with `\r\n` text to verify paste normalizes CRLF -> LF and replaces selection.
    visual.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("abc\r\ndef".to_owned()));
    });
    visual.simulate_keystrokes("ctrl-v");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.rust_edit_buffer(), "abc\ndef");
            assert_eq!(shell.rust_cursor_line_col(), (2, 3));
        })
        .unwrap();

    // Selecting all with `Ctrl+A` and pressing `Delete` clears buffer.
    visual.simulate_keystrokes("ctrl-a delete");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.rust_edit_buffer(), "");
            assert_eq!(shell.rust_cursor(), 0);
        })
        .unwrap();
}

#[gpui_kit::test]
fn wave19_utf8_multibyte_safety_and_click_to_position_with_ctrl_enter_hot_reload(
    cx: &mut TestAppContext,
) {
    let (handle, mut visual) = open_shell_window(cx, true);

    let utf8_dsl = r#"// café — π ≈ 3.14, 日本語 🔩
use cadio_design::Part;

pub fn plate() -> Part {
    let wall = 10.0;
    Part::new("plate").box_("base", wall, 12.0, 2.0, 3.0)
}
"#;
    call(
        &mut visual,
        &handle,
        "ui.rust_edit",
        json!({ "active": true, "text": utf8_dsl }),
    )
    .expect("open utf8 rust_edit");

    // 1. Click-to-position on `source:rust:line:1` (the UTF-8 comment line):
    //    Clicking near the left text edge places cursor at (1, 0); clicking mid-line places at
    //    (1, col > 0) on a valid UTF-8 boundary; clicking far right places at end of line 1.
    let line1 = find_handle(&mut visual, "source:rust:line:1");
    let left_pt = gpui_kit::point(gpui_kit::px(line1.x + 10.0), centre(&line1).y);
    visual.simulate_mouse_down(left_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_up(left_pt, MouseButton::Left, Modifiers::default());
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.rust_cursor_line_col(), (1, 0));
        })
        .unwrap();

    let mid_pt = gpui_kit::point(gpui_kit::px(line1.x + 28.0 + 44.0), centre(&line1).y);
    visual.simulate_mouse_down(mid_pt, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_up(mid_pt, MouseButton::Left, Modifiers::default());
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            let (line, col) = shell.rust_cursor_line_col();
            assert_eq!(line, 1);
            assert!(col > 0, "expected mid-line column > 0, got {col}");
            assert!(
                shell
                    .rust_edit_buffer()
                    .is_char_boundary(shell.rust_cursor())
            );
        })
        .unwrap();

    // Shift+click near right edge of line 1 extends selection to the end of line 1 (past `🔩`).
    let right_pt = gpui_kit::point(gpui_kit::px(line1.x + line1.width - 2.0), centre(&line1).y);
    visual.simulate_mouse_down(
        right_pt,
        MouseButton::Left,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    visual.simulate_mouse_up(
        right_pt,
        MouseButton::Left,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            let line1_len = "// café — π ≈ 3.14, 日本語 🔩".chars().count();
            assert_eq!(shell.rust_cursor_line_col(), (1, line1_len));
            let (s, e) = shell.rust_selection().expect("shift-click selection");
            assert!(shell.rust_edit_buffer().is_char_boundary(s));
            assert!(shell.rust_edit_buffer().is_char_boundary(e));
            assert!(shell.rust_edit_buffer()[s..e].contains("🔩"));
        })
        .unwrap();

    // Backspace deletes the selected UTF-8 suffix cleanly, then `ArrowLeft` + `Backspace` deletes
    // remaining multibyte chars without panicking; also test direct UTF-8 keystroke insertion.
    visual.simulate_keystrokes("backspace left backspace");
    visual.update(|window, cx| {
        window.dispatch_keystroke(
            Keystroke {
                modifiers: Modifiers::default(),
                key: "é".to_owned(),
                key_char: Some("é".to_owned()),
            },
            cx,
        );
    });
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert!(
                shell
                    .rust_edit_buffer()
                    .is_char_boundary(shell.rust_cursor())
            );
            assert!(shell.rust_edit_buffer().contains('é'));
        })
        .unwrap();

    // 2. Click `source:rust:line:5` (`    let wall = 10.0;`), change `10.0` -> `20.0` via keyboard,
    //    and press `Ctrl+Enter` to hot-reload the 3D solid!
    let line5 = find_handle(&mut visual, "source:rust:line:5");
    let line5_end = gpui_kit::point(gpui_kit::px(line5.x + line5.width - 2.0), centre(&line5).y);
    visual.simulate_mouse_down(line5_end, MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_up(line5_end, MouseButton::Left, Modifiers::default());
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(
                shell.rust_cursor_line_col(),
                (5, "    let wall = 10.0;".len())
            );
        })
        .unwrap();

    // Move left past `;`, `.`, `0`, `1` (5 chars: `;`, `0`, `.`, `0`, `1`), delete `1`, type `2`.
    visual.simulate_keystrokes("left left left left left delete 2");
    frame(&mut visual);
    handle
        .update(&mut visual, |shell, _, _| {
            assert!(
                shell.rust_edit_buffer().contains("let wall = 20.0;"),
                "expected wall = 20.0 in buffer:\n{}",
                shell.rust_edit_buffer()
            );
        })
        .unwrap();

    visual.simulate_keystrokes("ctrl-enter");
    frame(&mut visual);

    // 20 x 12 x (2 + 3) = 1200 volume
    assert!(!has_handle(&mut visual, "source:rust:error"));
    let report = call(&mut visual, &handle, "observe.report", json!({})).expect("report");
    let vol = report["volume"].as_f64().unwrap();
    assert!((vol - 1200.0).abs() < 1e-2, "expected 1200.0, got {vol}");
}

#[gpui_kit::test]
fn wave19_tokens_syntax_highlighting_and_ast_badges_in_dark_and_light(cx: &mut TestAppContext) {
    // 1. Verify pure `Tokens`-driven mapping for every `DslTokenKind` in both themes.
    for dark in [true, false] {
        let t = theme::tokens(dark);
        assert_eq!(Shell::rust_token_color(&t, DslTokenKind::Keyword), t.accent);
        assert_eq!(
            Shell::rust_token_color(&t, DslTokenKind::TypeOrBuilder),
            t.accent_ink
        );
        assert_eq!(Shell::rust_token_color(&t, DslTokenKind::Number), t.warning);
        assert_eq!(Shell::rust_token_color(&t, DslTokenKind::String), t.ok);
        assert_eq!(Shell::rust_token_color(&t, DslTokenKind::Comment), t.muted);
        assert_eq!(Shell::rust_token_color(&t, DslTokenKind::Operator), t.dim);
        assert_eq!(Shell::rust_token_color(&t, DslTokenKind::Identifier), t.ink);
        assert_eq!(Shell::rust_token_color(&t, DslTokenKind::Whitespace), t.ink);

        let sample = "// doc\nlet wall = 10.0;\nPart::new(\"plate\")";
        let tokens = tokenize_rust_dsl(sample);
        assert!(tokens.iter().any(|tok| tok.kind == DslTokenKind::Comment));
        assert!(tokens.iter().any(|tok| tok.kind == DslTokenKind::Keyword));
        assert!(tokens.iter().any(|tok| tok.kind == DslTokenKind::Number));
        assert!(
            tokens
                .iter()
                .any(|tok| tok.kind == DslTokenKind::TypeOrBuilder)
        );
        assert!(tokens.iter().any(|tok| tok.kind == DslTokenKind::String));
        assert!(tokens.iter().any(|tok| tok.kind == DslTokenKind::Operator));
    }

    // 2. Render L1/L2/L3 Rust DSL in Light theme first, verify AST badges, Strict AST Ownership
    //    refusals, lifted read-only mode, edit mode, and fixed chrome (`112 px` / `66 px`).
    let (handle, mut visual) = open_shell_window(cx, false);

    // Lifted read-only view from a document program.
    call(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 2.0, "above": 4.0 }),
    )
    .expect("seed box");
    call(
        &mut visual,
        &handle,
        "ui.source_mode",
        json!({ "mode": "rust" }),
    )
    .expect("rust mode");
    assert!(has_handle(&mut visual, "source:rust:line:1"));

    // Parametric authored Rust DSL with SingleVar, FormulaLocked, DirectLiteral, LoopLocked.
    let parametric = r#"// Parametric plate
use cadio_design::Part;

pub fn plate() -> Part {
    let wall = 10.0;
    let outer = wall * 2.0;
    let mut part = Part::new("plate")
        .box_("base", outer, wall, 2.0, 3.0);
    for i in 0..2 {
        part = part.box_(&format!("peg_{i}"), 2.0, 2.0, 1.0, 4.0);
    }
    part
}
"#;
    call(
        &mut visual,
        &handle,
        "doc.apply_rust_dsl",
        json!({ "source": parametric }),
    )
    .expect("apply parametric");

    assert!(has_handle(&mut visual, "source:rust:literal:5:0"));
    assert!(has_handle(&mut visual, "source:rust:lock:6:0"));
    assert!(has_handle(&mut visual, "source:rust:literal:8:0"));
    assert!(has_handle(&mut visual, "source:rust:lock:9:0"));

    // Toggle dark theme live and ensure all AST badges & chrome invariants hold.
    call(&mut visual, &handle, "ui.toggle_theme", json!({})).expect("toggle dark");
    assert!(has_handle(&mut visual, "source:rust:literal:5:0"));
    assert!(has_handle(&mut visual, "source:rust:lock:6:0"));

    // Strict AST Ownership refusal remains intact on FormulaLocked & LoopLocked.
    let formula_err = call(
        &mut visual,
        &handle,
        "ui.source_scrub",
        json!({ "line": 6, "nth": 0, "value": 50.0, "commit": true }),
    )
    .expect_err("FormulaLocked must refuse");
    assert!(
        formula_err["message"]
            .as_str()
            .unwrap_or("")
            .contains("formula-locked")
    );

    let loop_err = call(
        &mut visual,
        &handle,
        "ui.source_scrub",
        json!({ "line": 9, "nth": 0, "value": 5.0, "commit": true }),
    )
    .expect_err("LoopLocked must refuse");
    assert!(
        loop_err["message"]
            .as_str()
            .unwrap_or("")
            .contains("loop-locked")
    );

    // Fixed top (`112 px`) and bottom (`66 px`) chrome preserved in both read and edit mode.
    call(
        &mut visual,
        &handle,
        "ui.rust_edit",
        json!({ "active": true }),
    )
    .expect("enter edit");
    let viewport = find_handle(&mut visual, "viewport");
    let history = find_handle(&mut visual, "history");
    assert!((viewport.y - 136.0).abs() <= 1.0, "{viewport:?}");
    assert!((900.0 - history.y - 66.0).abs() <= 1.0, "{history:?}");
}
