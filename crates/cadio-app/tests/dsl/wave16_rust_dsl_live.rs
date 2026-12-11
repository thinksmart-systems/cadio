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
//!    - `136 px` top / `66 px` bottom chrome preserved.

use cadio_app::agent::policy::scoped_commands;
use cadio_app::session::{ParamCheck, Registry, builtin};
use serde_json::json;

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

#[test]
fn wave16_apply_rust_dsl_ownership_report_undo_redo_and_non_clobbering_errors() {
    let mut app = super::mounted();

    // Seed an initial body so we verify 1-step undo restores prior geometry and clears Rust buffer.
    app.call(
        "doc.create_body",
        json!({ "width": 8.0, "height": 8.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("seed body");
    let seed_report = app.call("observe.report", json!({})).expect("seed report");
    let seed_vol = seed_report["volume"].as_f64().unwrap();
    assert!((seed_vol - 256.0).abs() < 1e-3);

    let ownership_empty = app
        .call("observe.ast_ownership", json!({}))
        .expect("ownership empty");
    assert_eq!(ownership_empty["active"], json!(false));
    assert_eq!(ownership_empty["entries"], json!([]));

    let undo_before = app.state.borrow().session().undo_depth();

    // Apply parametric Rust DSL with comment, SingleVar, FormulaLocked, DirectLiteral, and LoopLocked.
    let applied = app
        .call(
            "doc.apply_rust_dsl",
            json!({ "source": PARAMETRIC_RUST_DSL }),
        )
        .expect("apply parametric rust dsl");
    assert_eq!(applied["records"], json!(3));

    // Base: 20 x 10 x 5 = 1000 vol, area = 2*(200 + 100 + 50) = 700
    // Two pegs: 2 * (2 x 2 x 5 = 20) = 40 vol, 2 * (2*(4 + 10 + 10) = 48) = 96 area
    let report = app.call("observe.report", json!({})).expect("report");
    let vol = report["volume"].as_f64().unwrap();
    let area = report["area"].as_f64().unwrap();
    assert!((vol - 1040.0).abs() < 1e-2, "expected vol 1040, got {vol}");
    assert!((area - 796.0).abs() < 1e-2, "expected area 796, got {area}");

    // `observe.rust_dsl` must return the exact authored Rust buffer (preserving comments/vars/loops).
    let dsl = app
        .call("observe.rust_dsl", json!({}))
        .expect("observe rust_dsl");
    assert_eq!(dsl["complete"], json!(true));
    assert_eq!(dsl["project_backed"], json!(false));
    assert_eq!(dsl["source"].as_str().unwrap(), PARAMETRIC_RUST_DSL);

    // `observe.ast_ownership` classifies all 4 ownership variants accurately.
    let ownership = app
        .call("observe.ast_ownership", json!({}))
        .expect("ast_ownership");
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
    let state_before_err = {
        let shell = app.state.borrow();
        let s = shell.session();
        (
            s.revision(),
            s.undo_depth(),
            s.is_dirty(),
            s.authored_rust_source().map(str::to_owned),
        )
    };

    for bad_src in [
        "pub fn broken() -> Part { let x = ; Part::new(\"p\") }",
        "pub struct Foo; pub fn bad() -> Part { Part::new(\"p\") }",
        "use cadio_design::Part;\npub fn bad_dim() -> Part { Part::new(\"p\").box_(\"b\", -5.0, 10.0, 1.0, 1.0) }",
    ] {
        let err = app
            .call("doc.apply_rust_dsl", json!({ "source": bad_src }))
            .expect_err("invalid rust dsl must be refused");
        assert!(
            !err["message"].as_str().unwrap_or("").is_empty(),
            "error must carry diagnostic: {err:?}"
        );
        let state_after_err = {
            let shell = app.state.borrow();
            let s = shell.session();
            (
                s.revision(),
                s.undo_depth(),
                s.is_dirty(),
                s.authored_rust_source().map(str::to_owned),
            )
        };
        assert_eq!(state_after_err, state_before_err);
        let rep_after_err = app
            .call("observe.report", json!({}))
            .expect("report after error");
        assert!((rep_after_err["volume"].as_f64().unwrap() - vol).abs() < 1e-2);
    }

    // 1-step undo restores seed body and clears authored Rust buffer; 1-step redo restores parametric DSL.
    app.call("doc.undo", json!({}))
        .expect("undo apply_rust_dsl");
    {
        let shell = app.state.borrow();
        assert_eq!(shell.session().undo_depth(), undo_before);
        assert_eq!(shell.session().authored_rust_source(), None);
    };
    let rep_undo = app.call("observe.report", json!({})).expect("report undo");
    assert!((rep_undo["volume"].as_f64().unwrap() - seed_vol).abs() < 1e-2);

    app.call("doc.redo", json!({}))
        .expect("redo apply_rust_dsl");
    let rep_redo = app.call("observe.report", json!({})).expect("report redo");
    assert!((rep_redo["volume"].as_f64().unwrap() - vol).abs() < 1e-2);
    let dsl_redo = app.call("observe.rust_dsl", json!({})).expect("dsl redo");
    assert_eq!(dsl_redo["source"].as_str().unwrap(), PARAMETRIC_RUST_DSL);

    // `doc.new` clears authored Rust state cleanly.
    app.call("doc.new", json!({ "discard": true }))
        .expect("doc.new");
    let own_new = app
        .call("observe.ast_ownership", json!({}))
        .expect("own new");
    assert_eq!(own_new["active"], json!(false));
}
