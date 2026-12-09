//! Bidirectional UI <-> DSL source-preserving round-trip tests and diagnostic/recovery tests.
//!
//! Covers:
//! 1. Source-preserving round-trips across comments, blank lines, `let` parameter bindings,
//!    and stable feature IDs during UI/session edits (parameter scrub/edit, feature edit, add,
//!    reorder, suppress, delete).
//! 2. Single-step `doc.undo` / `doc.redo` reverting BOTH B-Rep/session state and DSL source.
//! 3. Non-clobbering diagnostics & safe recovery on syntax errors (accurate line/col), cyclic
//!    parameter/dependency errors, and kernel refusals (impossible fillet, negative depth, invalid
//!    boolean).

use cadio_app::Shell;
use cadio_app::agent::{Host, Request, Response};
use cadio_design::{
    AstOwnership, append_feature, eval_rust_dsl, remove_feature, replace_literal_at,
    rewrite_ast_binding,
};
use cadio_kernel::mass::{area, volume};
use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, tessellate};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{TestAppContext, VisualTestContext};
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

fn call_shell(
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
    visual.update(|window, cx| window.render_frame(cx));
    out
}

fn host_call(host: &mut Host, id: &str, params: Value) -> Response {
    host.call(Request {
        id: id.to_owned(),
        params,
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    })
}

fn eval_body_metrics(source: &str) -> (bool, f64, f64) {
    let eval = eval_rust_dsl(source).expect("DSL evaluates");
    let part = &eval.parts[0];
    let primary = part.body().expect("part primary body builds");
    validate(&primary).expect("primary body validates");
    assert!(volume(&primary) > 0.0 && area(&primary) > 0.0);
    let tris = tessellate(&primary, primary.tolerance).expect("tessellate primary");
    assert!(is_closed(&tris));
    let mut boxes = std::collections::BTreeMap::<String, (f64, f64, f64)>::new();
    let mut holes = std::collections::BTreeMap::<String, Vec<f64>>::new();
    let doc = part.program(cadio_model::Unit::Millimetre);
    for rec in &doc.program {
        if rec.command == cadio_model::commands::CREATE_BODY
            && let Ok(p) = serde_json::from_value::<cadio_model::commands::CreateBodyParams>(
                rec.params.clone(),
            )
        {
            boxes.insert(rec.id.clone(), (p.width, p.height, p.below + p.above));
        } else if rec.command == "doc.cut_hole" {
            let target = rec.params["id"]
                .as_str()
                .expect("cut_hole target id")
                .to_owned();
            let r = rec.params["radius"].as_f64().expect("cut_hole radius");
            holes.entry(target).or_default().push(r);
        }
    }
    let mut total_vol = 0.0;
    let mut total_area = 0.0;
    for (id, (w, ht, d)) in &boxes {
        let mut cross_area = w * ht;
        let mut wall_perim = 2.0 * (w + ht);
        if let Some(radii) = holes.get(id) {
            for r in radii {
                cross_area -= std::f64::consts::PI * r * r;
                wall_perim += 2.0 * std::f64::consts::PI * r;
            }
        }
        total_vol += cross_area * d;
        total_area += 2.0 * cross_area + wall_perim * d;
    }
    (true, total_vol, total_area)
}

const COMMENTED_PARAMETRIC_SOURCE: &str = r#"// Header comment: Mounting Plate Fixture
// Preserve blank lines, comments, parameter bindings, and IDs.
use cadio_design::Part;

pub fn mount_plate() -> Part {
    // Primary plate width (SingleVar)
    let plate_w = 40.0;

    // Derived plate height (FormulaLocked)
    let plate_h = plate_w * 0.5;
    let bore_r = 3.0;

    Part::new("mount_plate")
        // Base solid extrusion
        .box_("base_body", plate_w, plate_h, 2.0, 4.0)
        // Secondary boss tab
        .box_("boss_tab", 10.0, 10.0, 0.5, 6.0)
        // Center mounting bore
        .cut_hole_at("center_bore", "base_body", 8.0, 0.0, bore_r)
}
"#;

#[gpui_kit::test]
fn ui_to_dsl_roundtrip_preserves_comments_blank_lines_ids_and_single_step_undo(
    cx: &mut TestAppContext,
) {
    let (handle, mut visual) = open_shell_window(cx);

    // 1. Load initial commented parametric DSL
    let applied = call_shell(
        &mut visual,
        &handle,
        "doc.apply_rust_dsl",
        json!({ "source": COMMENTED_PARAMETRIC_SOURCE }),
    )
    .expect("apply initial DSL");
    assert_eq!(applied["records"], json!(3));

    let (init_closed, init_vol, init_area) = eval_body_metrics(COMMENTED_PARAMETRIC_SOURCE);
    assert!(init_closed);
    let rep0 = call_shell(&mut visual, &handle, "observe.report", json!({})).expect("rep0");
    assert!((rep0["volume"].as_f64().unwrap() - init_vol).abs() < 1e-2);
    assert!((rep0["area"].as_f64().unwrap() - init_area).abs() < 1e-2);

    // 2. UI parameter scrub on `let plate_w = 40.0;` (line 7, nth 0) -> 50.0 (derived plate_h -> 25.0)
    call_shell(
        &mut visual,
        &handle,
        "ui.source_mode",
        json!({ "mode": "rust" }),
    )
    .expect("rust mode");
    let preview = call_shell(
        &mut visual,
        &handle,
        "ui.source_scrub",
        json!({ "line": 7, "nth": 0, "value": 45.0, "commit": false }),
    )
    .expect("preview scrub");
    assert_eq!(preview["committed"], json!(false));

    let commit = call_shell(
        &mut visual,
        &handle,
        "ui.source_scrub",
        json!({ "value": 50.0, "commit": true }),
    )
    .expect("commit scrub");
    assert_eq!(commit["committed"], json!(true));

    let dsl_after_param = call_shell(&mut visual, &handle, "observe.rust_dsl", json!({}))
        .expect("observe after param");
    let src_after_param = dsl_after_param["source"].as_str().unwrap();
    assert!(src_after_param.contains("let plate_w = 50.0;"));
    assert!(src_after_param.contains("// Header comment: Mounting Plate Fixture"));
    assert!(src_after_param.contains("// Derived plate height (FormulaLocked)"));
    assert!(src_after_param.contains("\n\n    // Derived plate height"));
    assert!(src_after_param.contains("let plate_h = plate_w * 0.5;"));
    assert!(src_after_param.contains(".box_(\"base_body\""));
    assert!(src_after_param.contains(".box_(\"boss_tab\""));
    assert!(src_after_param.contains(".cut_hole_at(\"center_bore\""));

    let (p_closed, p_vol, p_area) = eval_body_metrics(src_after_param);
    assert!(p_closed);
    let rep_param = call_shell(&mut visual, &handle, "observe.report", json!({})).expect("rep");
    assert!((rep_param["volume"].as_f64().unwrap() - p_vol).abs() < 1e-2);
    assert!((rep_param["area"].as_f64().unwrap() - p_area).abs() < 1e-2);

    // Single-step Undo reverts BOTH B-Rep/session state AND DSL source!
    call_shell(&mut visual, &handle, "doc.undo", json!({})).expect("undo param change");
    let rep_undo = call_shell(&mut visual, &handle, "observe.report", json!({})).expect("rep undo");
    assert!((rep_undo["volume"].as_f64().unwrap() - init_vol).abs() < 1e-2);
    let dsl_undo =
        call_shell(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("dsl undo");
    assert_eq!(
        dsl_undo["source"].as_str().unwrap(),
        COMMENTED_PARAMETRIC_SOURCE
    );

    // Redo restores the 50.0 parameter edit & DSL source
    call_shell(&mut visual, &handle, "doc.redo", json!({})).expect("redo param change");
    let dsl_redo =
        call_shell(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("dsl redo");
    assert_eq!(dsl_redo["source"].as_str().unwrap(), src_after_param);

    // 3. Feature literal edit via `replace_literal_at` (boss_tab width 10.0 -> 14.0)
    let edited_feature_src = replace_literal_at(
        src_after_param,
        "mount_plate",
        "boss_tab",
        0,
        "10.0",
        "14.0",
    )
    .expect("replace literal");
    call_shell(
        &mut visual,
        &handle,
        "doc.apply_rust_dsl",
        json!({ "source": edited_feature_src }),
    )
    .expect("apply feature literal edit");
    let (ef_closed, ef_vol, _) = eval_body_metrics(&edited_feature_src);
    assert!(ef_closed);
    let rep_ef = call_shell(&mut visual, &handle, "observe.report", json!({})).expect("rep ef");
    assert!((rep_ef["volume"].as_f64().unwrap() - ef_vol).abs() < 1e-2);

    // 4. Feature add via `append_feature`
    let added_src = append_feature(
        &edited_feature_src,
        "mount_plate",
        "aux_lug",
        "cadio_design::body_command(6.0, 6.0, 1.0, 3.0)",
    )
    .expect("append feature");
    call_shell(
        &mut visual,
        &handle,
        "doc.apply_rust_dsl",
        json!({ "source": added_src }),
    )
    .expect("apply added feature");
    assert!(added_src.contains("// Header comment: Mounting Plate Fixture"));
    assert!(added_src.contains(".feature(\"aux_lug\""));
    let (add_closed, add_vol, _) = eval_body_metrics(&added_src);
    assert!(add_closed);
    let rep_add = call_shell(&mut visual, &handle, "observe.report", json!({})).expect("rep add");
    assert!((rep_add["volume"].as_f64().unwrap() - add_vol).abs() < 1e-2);

    // 1-step Undo removes `aux_lug` from both B-Rep and DSL source
    call_shell(&mut visual, &handle, "doc.undo", json!({})).expect("undo add");
    let dsl_after_undo_add =
        call_shell(&mut visual, &handle, "observe.rust_dsl", json!({})).expect("dsl undo add");
    assert_eq!(
        dsl_after_undo_add["source"].as_str().unwrap(),
        edited_feature_src
    );
    let rep_undo_add =
        call_shell(&mut visual, &handle, "observe.report", json!({})).expect("rep undo add");
    assert!((rep_undo_add["volume"].as_f64().unwrap() - ef_vol).abs() < 1e-2);

    // 5. Feature delete via `remove_feature`
    let deleted_src =
        remove_feature(&edited_feature_src, "mount_plate", "boss_tab").expect("remove boss_tab");
    assert!(!deleted_src.contains("boss_tab"));
    assert!(deleted_src.contains("// Header comment: Mounting Plate Fixture"));
    assert!(deleted_src.contains(".box_(\"base_body\""));
    assert!(deleted_src.contains(".cut_hole_at(\"center_bore\""));
    call_shell(
        &mut visual,
        &handle,
        "doc.apply_rust_dsl",
        json!({ "source": deleted_src }),
    )
    .expect("apply deleted feature");
    let (del_closed, del_vol, _) = eval_body_metrics(&deleted_src);
    assert!(del_closed);
    let rep_del = call_shell(&mut visual, &handle, "observe.report", json!({})).expect("rep del");
    assert!((rep_del["volume"].as_f64().unwrap() - del_vol).abs() < 1e-2);

    // 6. Feature reorder: swap `boss_tab` and `base_body` order in source (with bore still targeting base_body)
    let reordered_src = edited_feature_src
        .replace(
            "        // Base solid extrusion\n        .box_(\"base_body\", plate_w, plate_h, 2.0, 4.0)\n        // Secondary boss tab\n        .box_(\"boss_tab\", 14.0, 10.0, 0.5, 6.0)",
            "        // Secondary boss tab\n        .box_(\"boss_tab\", 14.0, 10.0, 0.5, 6.0)\n        // Base solid extrusion\n        .box_(\"base_body\", plate_w, plate_h, 2.0, 4.0)",
        );
    assert_ne!(reordered_src, edited_feature_src);
    call_shell(
        &mut visual,
        &handle,
        "doc.apply_rust_dsl",
        json!({ "source": reordered_src }),
    )
    .expect("apply reordered features");
    let doc_state = call_shell(&mut visual, &handle, "observe.document", json!({})).expect("doc");
    let ids: Vec<&str> = doc_state["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["mount_plate/boss_tab", "mount_plate/base_body"]);

    // 7. Feature suppress (`doc.set_suppressed`) & single-step `doc.undo` restoring BOTH B-Rep and DSL source
    let pre_suppress_dsl = call_shell(&mut visual, &handle, "observe.rust_dsl", json!({}))
        .expect("pre suppress dsl")["source"]
        .as_str()
        .unwrap()
        .to_owned();
    let active_vol = |v: &mut _, h: &_| -> f64 {
        let doc = call_shell(v, h, "observe.document", json!({})).expect("observe.document");
        doc["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| !f["suppressed"].as_bool().unwrap_or(false))
            .filter_map(|f| f["volume"].as_f64())
            .sum()
    };
    let pre_suppress_vol = active_vol(&mut visual, &handle);

    call_shell(
        &mut visual,
        &handle,
        "doc.set_suppressed",
        json!({ "id": "mount_plate/boss_tab", "suppressed": true }),
    )
    .expect("suppress boss_tab");
    let sup_doc = call_shell(&mut visual, &handle, "observe.document", json!({})).expect("sup doc");
    let boss_suppressed = sup_doc["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "mount_plate/boss_tab")
        .and_then(|f| f["suppressed"].as_bool())
        .unwrap_or(false);
    assert!(boss_suppressed, "boss_tab must be marked suppressed");
    let sup_vol = active_vol(&mut visual, &handle);
    assert!(sup_vol < pre_suppress_vol - 100.0);

    // 1-step Undo brings back `boss_tab` AND restores the exact commented Rust DSL source!
    call_shell(&mut visual, &handle, "doc.undo", json!({})).expect("undo suppress");
    let undo_sup_vol = active_vol(&mut visual, &handle);
    assert!((undo_sup_vol - pre_suppress_vol).abs() < 1e-2);
    let undo_sup_dsl = call_shell(&mut visual, &handle, "observe.rust_dsl", json!({}))
        .expect("undo sup dsl")["source"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(undo_sup_dsl, pre_suppress_dsl);
}

#[test]
fn diagnostics_and_safe_recovery_on_syntax_cycles_and_kernel_refusals() {
    let mut host = Host::new();

    // Seed a valid baseline parametric DSL document
    let valid_res = host_call(
        &mut host,
        "doc.apply_rust_dsl",
        json!({ "source": COMMENTED_PARAMETRIC_SOURCE }),
    );
    assert!(valid_res.ok, "seed valid DSL: {valid_res:?}");

    let baseline_rev = host.session().revision();
    let baseline_undo = host.session().undo_depth();
    let baseline_src = host
        .session()
        .authored_rust_source()
        .expect("authored source")
        .to_owned();
    let baseline_vol = host_call(&mut host, "observe.report", json!({}))
        .result
        .unwrap()["volume"]
        .as_f64()
        .unwrap();

    let assert_uncorrupted = |h: &mut Host| {
        assert_eq!(h.session().revision(), baseline_rev);
        assert_eq!(h.session().undo_depth(), baseline_undo);
        assert_eq!(
            h.session().authored_rust_source(),
            Some(baseline_src.as_str())
        );
        let vol = host_call(h, "observe.report", json!({})).result.unwrap()["volume"]
            .as_f64()
            .unwrap();
        assert!((vol - baseline_vol).abs() < 1e-6);
    };

    // (a) Syntax error: accurate line/col diagnostic and preserves last valid B-Rep
    let syntax_err_src = "use cadio_design::Part;\n\npub fn broken() -> Part {\n    let bad = ;\n    Part::new(\"broken\")\n}\n";
    let eval_err = eval_rust_dsl(syntax_err_src).expect_err("syntax error must fail");
    assert_eq!(eval_err.line, 4, "expected line 4, got {eval_err:?}");
    assert!(
        eval_err.column >= 14,
        "expected col >= 14, got {eval_err:?}"
    );
    assert!(eval_err.message.contains("syntax error"));

    let syn_resp = host_call(
        &mut host,
        "doc.apply_rust_dsl",
        json!({ "source": syntax_err_src }),
    );
    assert!(!syn_resp.ok, "syntax error must refuse");
    let syn_msg = syn_resp.error.as_ref().unwrap()["message"]
        .as_str()
        .unwrap();
    assert!(syn_msg.contains("line 4:"), "got {syn_msg}");
    assert_uncorrupted(&mut host);

    // (b) Cyclic parameter / dependency errors & recovery once resolved
    let cyclic_param_src = r#"
use cadio_design::Part;
pub fn cycle_part() -> Part {
    Part::new("cycle_part")
        .param("a", "b + 1")
        .param("b", "a + 1")
        .box_("base", 20.0, 20.0, 2.0, 2.0)
}
"#;
    let cyc_resp = host_call(
        &mut host,
        "doc.apply_rust_dsl",
        json!({ "source": cyclic_param_src }),
    );
    assert!(!cyc_resp.ok, "cyclic parameters must refuse");
    let cyc_msg = cyc_resp.error.as_ref().unwrap()["message"]
        .as_str()
        .unwrap();
    assert!(
        cyc_msg.contains("cycle"),
        "expected cycle message, got {cyc_msg}"
    );
    assert_uncorrupted(&mut host);

    // Undefined forward reference (`y` used before definition on line 4)
    let undef_dep_src = "use cadio_design::Part;\npub fn fwd() -> Part {\n    let x = y + 1.0;\n    let y = x + 1.0;\n    Part::new(\"fwd\").box_(\"b\", x, y, 1.0, 1.0)\n}\n";
    let undef_err = eval_rust_dsl(undef_dep_src).expect_err("forward ref must fail");
    assert_eq!(undef_err.line, 3);
    let undef_resp = host_call(
        &mut host,
        "doc.apply_rust_dsl",
        json!({ "source": undef_dep_src }),
    );
    assert!(!undef_resp.ok);
    assert_uncorrupted(&mut host);

    // (c) Kernel refusals:
    // 1. Impossible fillet radius (50.0 on 10x10x4 box)
    let impossible_fillet = r#"
use cadio_design::Part;
pub fn bad_fillet() -> Part {
    Part::new("bad_fillet")
        .box_("b", 10.0, 10.0, 2.0, 2.0)
        .fillet("f", "b", 50.0)
}
"#;
    let fillet_resp = host_call(
        &mut host,
        "doc.apply_rust_dsl",
        json!({ "source": impossible_fillet }),
    );
    assert!(!fillet_resp.ok, "impossible fillet must refuse");
    assert!(
        !fillet_resp.error.as_ref().unwrap()["message"]
            .as_str()
            .unwrap()
            .is_empty()
    );
    assert_uncorrupted(&mut host);

    // 2. Negative depth (`below = -2.0`)
    let negative_depth = r#"
use cadio_design::Part;
pub fn bad_depth() -> Part {
    Part::new("bad_depth").box_("b", 20.0, 20.0, -2.0, 4.0)
}
"#;
    let depth_resp = host_call(
        &mut host,
        "doc.apply_rust_dsl",
        json!({ "source": negative_depth }),
    );
    assert!(!depth_resp.ok, "negative depth must refuse");
    assert_uncorrupted(&mut host);

    // 3. Invalid boolean (self-union & missing operand)
    for bad_bool in [
        "use cadio_design::Part;\npub fn bad_b() -> Part {\n    Part::new(\"bad_b\").box_(\"a\", 10.0, 10.0, 1.0, 1.0).union(\"u\", \"a\", \"a\")\n}\n",
        "use cadio_design::Part;\npub fn bad_b2() -> Part {\n    Part::new(\"bad_b2\").box_(\"a\", 10.0, 10.0, 1.0, 1.0).subtract(\"s\", \"a\", \"missing\")\n}\n",
    ] {
        let bool_resp = host_call(
            &mut host,
            "doc.apply_rust_dsl",
            json!({ "source": bad_bool }),
        );
        assert!(!bool_resp.ok, "invalid boolean must refuse");
        assert_uncorrupted(&mut host);
    }

    // Recovery: resolve the cyclic parameter and apply cleanly -> B-Rep updates to exact expected volume!
    let resolved_src = r#"
use cadio_design::Part;
pub fn recovered_part() -> Part {
    Part::new("recovered_part")
        .param("a", "10")
        .param("b", "a * 2")
        .box_("base", 20.0, 20.0, 2.0, 2.0)
        .bind("base.width", "b")
}
"#;
    let recovered = host_call(
        &mut host,
        "doc.apply_rust_dsl",
        json!({ "source": resolved_src }),
    );
    assert!(recovered.ok, "recovery must succeed: {recovered:?}");
    let rec_vol = host_call(&mut host, "observe.report", json!({}))
        .result
        .unwrap()["volume"]
        .as_f64()
        .unwrap();
    // 20 * 20 * 4 = 1600
    assert!((rec_vol - 1600.0).abs() < 1e-3, "got {rec_vol}");

    // And test direct `rewrite_ast_binding` error on FormulaLocked vs SingleVar
    let eval = eval_rust_dsl(COMMENTED_PARAMETRIC_SOURCE).unwrap();
    let formula_own = eval.binding(0, "height").unwrap();
    assert!(matches!(formula_own, AstOwnership::FormulaLocked { .. }));
    assert!(rewrite_ast_binding(COMMENTED_PARAMETRIC_SOURCE, formula_own, 30.0).is_err());
    let single_own = eval.binding(0, "width").unwrap();
    assert!(matches!(single_own, AstOwnership::SingleVar { .. }));
    let rewritten = rewrite_ast_binding(COMMENTED_PARAMETRIC_SOURCE, single_own, 60.0).unwrap();
    assert!(rewritten.contains("let plate_w = 60.0;"));
}
