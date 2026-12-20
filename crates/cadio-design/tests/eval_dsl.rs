#![allow(clippy::expect_used, reason = "test fixtures")]
use std::path::Path;

use cadio_design::{
    AstOwnership, EditError, Manifest, emit_with_assemblies, eval_rust_dsl, lift_document,
    rewrite_ast_binding,
};
use cadio_model::Document;
use cadio_model::commands::{
    BOOLEAN, CREATE_BODY, CREATE_PROFILE, DIMENSION, FILLET, FIT, MATE, OCCURRENCE, SHELL,
};

fn read_benchmark(filename: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/benchmarks")
        .join(filename);
    std::fs::read_to_string(&path).expect("read benchmark .cadio")
}

/// Collect every `f64` leaf in a JSON `Value` with its dot/index path.
fn collect_json_numbers(val: &serde_json::Value, prefix: &str, out: &mut Vec<(String, f64)>) {
    match val {
        serde_json::Value::Number(n) if n.is_f64() => {
            // Skip integer-only index/count fields (`vertex`, `segment`, `a`, `b`, `line`, `arc`,
            // `after`, `index`, `quantity`, `edges[...]`).
            let leaf = prefix.rsplit('.').next().unwrap_or(prefix);
            let is_index_or_count = matches!(
                leaf,
                "vertex" | "segment" | "a" | "b" | "line" | "arc" | "after" | "index" | "quantity"
            ) || prefix.starts_with("edges[");
            if !is_index_or_count && let Some(v) = n.as_f64() {
                out.push((prefix.to_owned(), v));
            }
        }
        serde_json::Value::Array(arr) => {
            for (i, item) in arr.iter().enumerate() {
                let path = if prefix.is_empty() {
                    format!("[{i}]")
                } else {
                    format!("{prefix}[{i}]")
                };
                collect_json_numbers(item, &path, out);
            }
        }
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                let path = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                collect_json_numbers(v, &path, out);
            }
        }
        _ => {}
    }
}

#[test]
fn round_trips_lifted_nema17_bracket_and_other_benchmarks() {
    for filename in [
        "nema17_bracket.cadio",
        "flanged_coupling.cadio",
        "enclosure_shell.cadio",
    ] {
        let raw = read_benchmark(filename);
        let original = Document::parse(&raw).expect("parse benchmark");
        let lifted = lift_document(&original);
        assert!(
            lifted.is_complete(),
            "{filename} must lift completely: {:?}",
            lifted.unlifted
        );

        let evaluated = eval_rust_dsl(&lifted.source)
            .unwrap_or_else(|e| panic!("{filename} failed eval_rust_dsl: {e}"));

        assert_eq!(
            evaluated.document.program.len(),
            original.program.len(),
            "{filename} record count mismatch"
        );
        // In these benchmarks each occurrence before another creation supplies
        // its layout. It must precede that creation. The final assembly follows.
        for (idx, (orig_rec, eval_rec)) in original
            .program
            .iter()
            .zip(evaluated.document.program.iter())
            .enumerate()
        {
            assert_eq!(
                eval_rec.command, orig_rec.command,
                "{filename} record {idx} command mismatch"
            );
            let mut orig_nums = Vec::new();
            let mut eval_nums = Vec::new();
            collect_json_numbers(&orig_rec.params, "", &mut orig_nums);
            collect_json_numbers(&eval_rec.params, "", &mut eval_nums);
            // Every numeric parameter present in the original `.cadio` must match identically,
            // and any additional zero-valued defaults serialized by typed `CreateProfileParams`
            // (`at`, `width`, `height`) must be `0.0`.
            for (ok, ov) in &orig_nums {
                let (_, ev) = eval_nums
                    .iter()
                    .find(|(ek, _)| ek == ok)
                    .unwrap_or_else(|| {
                        panic!("{filename} record {idx} missing key `{ok}` in {eval_nums:?}")
                    });
                assert!(
                    (ev - ov).abs() < 1e-6,
                    "{filename} record {idx} key `{ok}` value mismatch: {ev} vs {ov}"
                );
            }
            for (ek, ev) in &eval_nums {
                if !orig_nums.iter().any(|(ok, _)| ok == ek) {
                    assert!(
                        matches!(ek.as_str(), "at" | "width" | "height") && ev.abs() < 1e-9,
                        "{filename} record {idx} unexpected extra numeric field `{ek}`={ev}"
                    );
                }
                // Every emitted numeric parameter must be classified in AstBindingMap.
                let own = evaluated.bindings.get(idx, ek).unwrap_or_else(|| {
                    panic!("{filename} missing AstBindingMap for ({idx}, {ek})")
                });
                assert!(
                    (own.value() - ev).abs() < 1e-6,
                    "{filename} ownership value mismatch at ({idx}, {ek})"
                );
            }
        }

        // Canonical text round-trips cleanly through Document::parse.
        let canonical = evaluated.document.to_text();
        let reparsed = Document::parse(&canonical).expect("reparsed canonical document");
        assert_eq!(reparsed.program.len(), original.program.len());
    }

    // Check specific nema17_bracket DirectLiteral spans & part validation.
    let nema_raw = read_benchmark("nema17_bracket.cadio");
    let nema_lifted = lift_document(&Document::parse(&nema_raw).unwrap());
    let nema_eval = eval_rust_dsl(&nema_lifted.source).expect("eval nema17");
    nema_eval.parts[0]
        .validate()
        .expect("lifted nema17 part validates cleanly");

    let hole_r = nema_eval
        .binding(4, "radius")
        .expect("cut_hole radius binding");
    match hole_r {
        AstOwnership::DirectLiteral {
            byte_start,
            byte_end,
            value,
            ..
        } => {
            assert!((*value - 11.0).abs() < 1e-9);
            assert_eq!(&nema_lifted.source[*byte_start..*byte_end], "11.0");
        }
        other => panic!("expected DirectLiteral, got {other:?}"),
    }

    // Negative literal `-2.5` inside `mm(-2.5)` includes the minus sign in its byte span.
    let place_x = nema_eval.binding(5, "x").expect("place x binding");
    match place_x {
        AstOwnership::DirectLiteral {
            byte_start,
            byte_end,
            value,
            ..
        } => {
            assert!((*value - (-2.5)).abs() < 1e-9);
            assert_eq!(&nema_lifted.source[*byte_start..*byte_end], "-2.5");
        }
        other => panic!("expected DirectLiteral for -2.5, got {other:?}"),
    }
}

#[test]
fn evaluates_let_params_math_formulas_loops_and_all_l1_l2_l3_builders() {
    let source = r#"
use cadio_design::{
    ArcTarget, Assembly, Part, Placement, Plane, Rule, Sketch, body_command, mm,
};
use cadio_model::commands::{BooleanParams, Command, CreateBodyParams};

pub fn bracket() -> Part {
    // Scalar parameters and math formulas
    let base_w: f64 = 40.0;
    let wall = 2.5;
    let derived_h = (base_w + 10.0) * 0.5 + (-2.0).abs();
    let trig_r = (std::f64::consts::PI / 6.0).sin() * 10.0 + 16.0_f64.sqrt().min(10.0).max(2.0);
    let math_check = 2.0_f64.powi(3) + 4.0_f64.powf(0.5) + (1.7_f64.floor() + 1.2_f64.ceil() + 2.6_f64.round());
    let deg_rad = 180.0_f64.to_radians().to_degrees() + (pi - std::f64::consts::PI) + 3.0_f64.cos() + 0.0_f64.tan();

    let mut part = Part::new("bracket")
        .param("extra_p", "12")
        .box_("b1", base_w, derived_h, wall, 3.0)
        .box_on("b2", "xz", 12.0, 8.0, 1.0, 1.0)
        .box_named("b3", "Named Box", 10.0, 10.0, 1.0, 1.0)
        .box_on_named("b4", "yz", "YZ Box", 8.0, 8.0, 1.0, 1.0)
        .cylinder("c1", 3.0, 10.0)
        .cylinder_named("c2", "Pin", 2.0, 8.0)
        .slot("s1", 20.0, 6.0, 4.0)
        .slot_on("s2", "xz", 18.0, 5.0, 4.0)
        .slot_named("s3", "Guide Slot", 16.0, 4.0, 3.0)
        .slot_on_named("s4", "yz", "Side Slot", 14.0, 4.0, 3.0)
        .revolve("r1", 5.0, 15.0, 15.0, 6.0)
        .revolve_named("r2", "Collar", 4.0, 12.0, 10.0, 5.0)
        .revolve_about("r3", "x", 360.0, 3.0, 9.0, 9.0, 4.0, Some("X Ring"))
        .cut_hole("h1", "b1", 4.0)
        .cut_hole_at("h2", "b1", 5.0, -5.0, 2.0)
        .fillet("f1", "b1", 1.0)
        .fillet_edges("f2", "b3", [0, 2], 0.5)
        .shell("sh1", "b4", 1.2, "top")
        .union("u1", "b1", "b2")
        .subtract("sub1", "u1", "c1")
        .intersect("int1", "b3", "c2")
        .place_feature("p1", "c2", Placement::at(mm(1.0), mm(2.0), mm(3.0)).turned(45.0).tilted(15.0).rolled(30.0))
        .hide("hid1", "c2", true)
        .dimension("dim1", "sk1", 0, "length", math_check + deg_rad)
        .sketch(
            "sk1",
            Sketch::on(Plane::XY)
                .named("Main Profile")
                .at(mm(1.5))
                .closed_loop([[0.0, 0.0], [30.0, 0.0], [30.0, 20.0], [15.0, 20.0], [0.0, 20.0]])
                .arc(2, [22.5, 25.0])
                .hole([[5.0, 5.0], [10.0, 5.0], [10.0, 10.0], [5.0, 10.0]])
                .constrain(|c| {
                    c.fixed(0, 0.0, 0.0)
                        .horizontal(0)
                        .vertical(1)
                        .distance(0, 1, 30.0)
                        .parallel(0, 3)
                        .perpendicular(0, 1)
                        .equal(1, 4)
                        .concentric(2, ArcTarget::SketchArc(2))
                        .concentric_circle(2, 0, [22.5, 15.0])
                        .tangent(3, 2)
                        .radius(2, trig_r);
                })
                .extrude(2.0, 4.0),
        )
        .sketch(
            "sk2",
            Sketch::xz()
                .points([[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]])
                .extrude_symmetric(6.0),
        )
        .sketch(
            "sk3",
            Sketch::yz()
                .points([[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]])
                .extrude_on(Plane::XY, 1.0, 2.0),
        )
        .set_constraints("sc1", "sk2", |c| {
            c.horizontal(0);
            c.radius(1, 5.0);
        })
        .feature("l3_box", body_command(15.0, 15.0, 1.0, 1.0))
        .expect("l3 box")
        .feature("l3_bool", Command::Boolean(BooleanParams {
            a: "b1".to_owned(),
            b: "l3_box".to_owned(),
            operation: "union".to_owned(),
            ..Default::default()
        }))
        .expect("l3 bool")
        .feature("l3_struct", Command::CreateBody(CreateBodyParams {
            width: 11.0,
            ..Default::default()
        }))?
        .bind("b2.width", "extra_p * 2")
        .rule(Rule::MinWall(mm(1.0)));

    for i in 0..3 {
        part = part.cut_hole_at(&format!("loop_hole_{i}"), "b1", (i as f64) * 5.0, 0.0, 1.5);
    }
    for j in 1..=2 {
        part = part.cylinder(&format!("loop_cyl_{j}"), 1.0, (j as f64) * 4.0);
    }
    part
}

pub fn product() -> Result<Assembly, String> {
    let mut assembly = Assembly::new("product");
    for (x, y, z) in [(-10.0, -10.0, 0.0), (10.0, 10.0, 5.0)] {
        assembly = assembly.place("bracket", Placement::at(mm(x), mm(y), mm(z)), 1)?;
    }
    assembly = assembly.fit("product/bracket#1", "product/bracket#2", mm(0.2), mm(0.05))?;
    Ok(assembly)
}
"#;

    let eval = eval_rust_dsl(source).expect("DSL evaluation must succeed");
    assert_eq!(eval.parts.len(), 1);
    assert_eq!(eval.assemblies.len(), 1);

    // Check document.parameters populated and resolved cleanly.
    assert_eq!(
        eval.document.parameters.get("base_w").map(String::as_str),
        Some("40.0")
    );
    assert_eq!(
        eval.document.parameters.get("wall").map(String::as_str),
        Some("2.5")
    );
    assert_eq!(
        eval.document.parameters.get("extra_p").map(String::as_str),
        Some("12")
    );
    assert!(eval.document.parameters.contains_key("derived_h"));
    assert!(eval.document.parameters.contains_key("trig_r"));

    let evaluated_params = eval
        .document
        .evaluate_parameters()
        .expect("document.evaluate_parameters() must succeed");
    assert!((evaluated_params["derived_h"] - 27.0).abs() < 1e-9);
    // sin(pi/6)*10 + clamp(sqrt(16), 2, 10) = 5.0 + 4.0 = 9.0
    assert!((evaluated_params["trig_r"] - 9.0).abs() < 1e-9);
    // 8 + 2 + (1 + 2 + 3) = 16
    assert!((evaluated_params["math_check"] - 16.0).abs() < 1e-9);

    // Record 0: `bracket/b1` (`box_`)
    assert_eq!(eval.document.program[0].command, CREATE_BODY);
    assert_eq!(eval.document.program[0].params["width"], 40.0);
    assert_eq!(eval.document.program[0].params["height"], 27.0);
    assert_eq!(eval.document.program[0].params["below"], 2.5);
    assert_eq!(eval.document.program[0].params["above"], 3.0);

    // Record 1: `bracket/b2` has explicit `.bind("b2.width", "extra_p * 2")` -> 24.0 + FormulaLocked
    assert_eq!(eval.document.program[1].params["width"], 24.0);
    assert!(matches!(
        eval.binding(1, "width"),
        Some(AstOwnership::FormulaLocked { value, .. }) if (*value - 24.0).abs() < 1e-9
    ));

    // Ownership checks for record 0 (`b1`):
    assert!(matches!(
        eval.binding(0, "width"),
        Some(AstOwnership::SingleVar { name, value, .. }) if name == "base_w" && (*value - 40.0).abs() < 1e-9
    ));
    assert!(matches!(
        eval.binding(0, "height"),
        Some(AstOwnership::FormulaLocked { value, .. }) if (*value - 27.0).abs() < 1e-9
    ));
    assert!(matches!(
        eval.binding(0, "below"),
        Some(AstOwnership::SingleVar { name, value, .. }) if name == "wall" && (*value - 2.5).abs() < 1e-9
    ));
    assert!(matches!(
        eval.binding(0, "above"),
        Some(AstOwnership::DirectLiteral { value, .. }) if (*value - 3.0).abs() < 1e-9
    ));

    // Sketch constraints (`sk1#constraints`)
    let sk1_constraints_idx = eval
        .document
        .program
        .iter()
        .position(|r| r.id == "bracket/sk1#constraints")
        .expect("sk1#constraints record");
    let constraints = eval.document.program[sk1_constraints_idx].params["constraints"]
        .as_array()
        .unwrap();
    assert_eq!(constraints.len(), 11);
    assert!(matches!(
        eval.binding(sk1_constraints_idx, "constraints[10].value"),
        Some(AstOwnership::FormulaLocked { value, .. }) if (*value - 9.0).abs() < 1e-9
    ));

    // Symmetric sketch (`sk2`) locks `below`/`above` via `* 0.5` formula.
    let sk2_idx = eval
        .document
        .program
        .iter()
        .position(|r| r.id == "bracket/sk2")
        .expect("sk2 record");
    assert_eq!(eval.document.program[sk2_idx].command, CREATE_PROFILE);
    assert_eq!(eval.document.program[sk2_idx].params["below"], 3.0);
    assert_eq!(eval.document.program[sk2_idx].params["above"], 3.0);
    assert!(matches!(
        eval.binding(sk2_idx, "below"),
        Some(AstOwnership::FormulaLocked { .. })
    ));

    // `sk3` used `.extrude_on(Plane::XY, 1.0, 2.0)`
    let sk3_idx = eval
        .document
        .program
        .iter()
        .position(|r| r.id == "bracket/sk3")
        .expect("sk3 record");
    assert_eq!(eval.document.program[sk3_idx].params["plane"], "xy");
    assert_eq!(eval.document.program[sk3_idx].params["below"], 1.0);
    assert_eq!(eval.document.program[sk3_idx].params["above"], 2.0);

    // Loop records (`loop_hole_0..2`, `loop_cyl_1..2`, and assembly occurrences in tuple loop)
    let lh0 = eval
        .document
        .program
        .iter()
        .position(|r| r.id == "bracket/loop_hole_0")
        .expect("loop_hole_0");
    assert!(matches!(
        eval.binding(lh0, "hole_x"),
        Some(AstOwnership::LoopLocked { .. })
    ));
    assert!(matches!(
        eval.binding(lh0, "radius"),
        Some(AstOwnership::LoopLocked { .. })
    ));

    let occ_indices: Vec<usize> = eval
        .document
        .program
        .iter()
        .enumerate()
        .filter(|(_, r)| r.command == OCCURRENCE)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(occ_indices.len(), 2);
    assert_eq!(eval.document.program[occ_indices[0]].params["x"], -10.0);
    assert_eq!(eval.document.program[occ_indices[1]].params["z"], 5.0);
    assert!(matches!(
        eval.binding(occ_indices[0], "x"),
        Some(AstOwnership::LoopLocked { .. })
    ));

    // Fit record
    let fit_idx = eval
        .document
        .program
        .iter()
        .position(|r| r.command == FIT)
        .expect("fit record");
    assert_eq!(eval.document.program[fit_idx].params["declared"], 0.2);
    assert!(matches!(
        eval.binding(fit_idx, "declared"),
        Some(AstOwnership::DirectLiteral { value, .. }) if (*value - 0.2).abs() < 1e-9
    ));

    // Check remaining commands are present
    assert!(eval.document.program.iter().any(|r| r.command == FILLET));
    assert!(eval.document.program.iter().any(|r| r.command == SHELL));
    assert!(eval.document.program.iter().any(|r| r.command == BOOLEAN));
    assert!(eval.document.program.iter().any(|r| r.command == DIMENSION));
}

#[test]
fn strict_ast_ownership_rewrites_literals_and_single_vars_and_refuses_locked() {
    let source = r#"// Top design comment
use cadio_design::Part;

pub fn plate() -> Part {
    let width: f64 = 40.0; // primary width
    let height = width * 0.5; // derived formula
    let mut part = Part::new("plate")
        .box_("base", width, height, 2.0, 2.5);
    for i in 0..2 {
        part = part.cut_hole_at(&format!("h_{i}"), "base", (i as f64) * 10.0, 0.0, 1.5);
    }
    part
}
"#;

    let eval = eval_rust_dsl(source).expect("eval succeeds");
    eval.parts[0].validate().expect("evaluated part validates");

    // Verify an evaluated Part builds real 3D kernel geometry via `Part::body()`.
    let buildable = eval_rust_dsl(
        "use cadio_design::Part;\npub fn p() -> Part {\n    let w = 40.0;\n    Part::new(\"p\").box_(\"b\", w, w * 0.5, 2.0, 2.0).cut_hole(\"h\", \"b\", 4.0)\n}\n",
    )
    .expect("eval buildable");
    let body = buildable.parts[0]
        .body()
        .expect("evaluated part builds 3D body");
    assert!(cadio_kernel::mass::volume(&body) > 0.0);

    // 1. DirectLiteral write-back (`above = 2.5` -> `4.75`)
    let above_own = eval.binding(0, "above").expect("above ownership");
    assert!(above_own.is_writable());
    let edited_lit = rewrite_ast_binding(source, above_own, 4.75).expect("DirectLiteral rewrites");
    assert!(edited_lit.contains(".box_(\"base\", width, height, 2.0, 4.75);"));
    assert!(edited_lit.contains("// Top design comment"));
    assert!(edited_lit.contains("let height = width * 0.5; // derived formula"));
    assert!(edited_lit.contains("for i in 0..2 {"));
    let re_eval_lit = eval_rust_dsl(&edited_lit).expect("re-eval after DirectLiteral rewrite");
    assert_eq!(re_eval_lit.document.program[0].params["above"], 4.75);

    // 2. SingleVar write-back (`let width: f64 = 40.0;` -> `60.0`) updates `width` AND `height`!
    let width_own = eval.binding(0, "width").expect("width ownership");
    assert!(width_own.is_writable());
    let edited_var = rewrite_ast_binding(source, width_own, 60.0).expect("SingleVar rewrites");
    assert!(edited_var.contains("let width: f64 = 60.0; // primary width"));
    assert!(edited_var.contains("let height = width * 0.5; // derived formula"));
    let re_eval_var = eval_rust_dsl(&edited_var).expect("re-eval after SingleVar rewrite");
    assert_eq!(re_eval_var.document.program[0].params["width"], 60.0);
    assert_eq!(re_eval_var.document.program[0].params["height"], 30.0);

    // 3. FormulaLocked refusal (`height = width * 0.5` on line 6)
    let height_own = eval.binding(0, "height").expect("height ownership");
    assert!(!height_own.is_writable());
    let err_formula =
        rewrite_ast_binding(source, height_own, 25.0).expect_err("FormulaLocked must refuse");
    match &err_formula {
        EditError::FormulaLocked { expr, line } => {
            assert_eq!(*line, 6);
            assert!(expr.contains("width * 0.5"), "got {expr}");
        }
        other => panic!("expected FormulaLocked, got {other:?}"),
    }
    let msg = err_formula.to_string();
    assert!(
        msg.contains("line 6") && msg.contains("width * 0.5"),
        "{msg}"
    );

    // 4. LoopLocked refusal (`hole_x` inside `for i in 0..2` on line 9)
    let loop_x_own = eval.binding(1, "hole_x").expect("loop hole_x ownership");
    assert!(!loop_x_own.is_writable());
    let err_loop =
        rewrite_ast_binding(source, loop_x_own, 5.0).expect_err("LoopLocked must refuse");
    match &err_loop {
        EditError::LoopLocked { loop_line, .. } => {
            assert_eq!(*loop_line, 9);
        }
        other => panic!("expected LoopLocked, got {other:?}"),
    }
    let loop_msg = err_loop.to_string();
    assert!(loop_msg.contains("line 9"), "{loop_msg}");

    // 5. Non-finite new_value is refused
    let err_nan =
        rewrite_ast_binding(source, above_own, f64::NAN).expect_err("NaN replacement must refuse");
    assert!(matches!(err_nan, EditError::InvalidValue(_)));
}

#[test]
fn refuses_unsupported_rust_syntax_and_invalid_dsl_with_line_and_column() {
    // 1. Syntax error
    let err_syntax = eval_rust_dsl("pub fn broken( {").expect_err("syntax error");
    assert_eq!(err_syntax.line, 1);
    assert!(err_syntax.column >= 1);

    // 2. Arbitrary `if` / `while` / `struct`
    let with_if = "use cadio_design::Part;\npub fn p() -> Part {\n    if true { return Part::new(\"p\"); }\n    Part::new(\"p\")\n}\n";
    let err_if = eval_rust_dsl(with_if).expect_err("if expression must refuse");
    assert_eq!(err_if.line, 3);
    assert!(err_if.column >= 5);

    let with_struct = "struct Bad;\n";
    let err_struct = eval_rust_dsl(with_struct).expect_err("struct item must refuse");
    assert_eq!(err_struct.line, 1);

    // 3. Unsupported macro (`println!`)
    let with_macro = "use cadio_design::Part;\npub fn p() -> Part {\n    println!(\"hi\");\n    Part::new(\"p\")\n}\n";
    let err_macro = eval_rust_dsl(with_macro).expect_err("println! must refuse");
    assert_eq!(err_macro.line, 3);

    // 4. Division by zero
    let div_zero = "use cadio_design::Part;\npub fn p() -> Part {\n    let x = 10.0 / 0.0;\n    Part::new(\"p\").box_(\"b\", x, 10.0, 1.0, 1.0)\n}\n";
    let err_div = eval_rust_dsl(div_zero).expect_err("division by zero must refuse");
    assert_eq!(err_div.line, 3);
    assert!(err_div.message.contains("zero"), "{err_div}");

    // 5. Duplicate feature id (must return DslEvalError, never panic!)
    let dup_id = "use cadio_design::Part;\npub fn p() -> Part {\n    Part::new(\"p\")\n        .box_(\"b\", 10.0, 10.0, 1.0, 1.0)\n        .box_(\"b\", 20.0, 20.0, 1.0, 1.0)\n}\n";
    let err_dup = eval_rust_dsl(dup_id).expect_err("duplicate id must refuse");
    assert_eq!(err_dup.line, 5);
    assert!(err_dup.message.contains("duplicate"), "{err_dup}");

    // 6. Unknown identifier
    let unknown_var = "use cadio_design::Part;\npub fn p() -> Part {\n    Part::new(\"p\").box_(\"b\", missing_var, 10.0, 1.0, 1.0)\n}\n";
    let err_unk = eval_rust_dsl(unknown_var).expect_err("unknown var must refuse");
    assert_eq!(err_unk.line, 3);
    assert!(err_unk.message.contains("missing_var"), "{err_unk}");
}

#[test]
fn evaluates_assembly_mates_with_ast_ownership_and_lift_round_trip() {
    let source = r#"use cadio_design::{Assembly, MateKind, Part, Placement, TopologyAnchor, mm};

pub fn base() -> Part {
    Part::new("base").box_("body", 30.0, 30.0, 2.0, 2.0)
}

pub fn lid() -> Part {
    Part::new("lid").box_("body", 20.0, 20.0, 1.0, 1.0)
}

pub fn link() -> Part {
    Part::new("link").box_("body", 10.0, 6.0, 1.0, 1.0)
}

pub fn rig() -> Result<Assembly, String> {
    let gap: f64 = 5.0;
    let derived_angle = gap * 9.0;
    let mut asm = Assembly::new("rig")
        .place("base", Placement::at(mm(10.0), mm(-4.0), mm(0.0)), 1)?
        .place("lid", Placement::origin(), 1)?
        .place("link", Placement::origin(), 1)?
        .mate(
            "m_dist",
            TopologyAnchor {
                entity: "rig/base#1".to_owned(),
                origin: [0.0, 0.0, 2.0],
                normal: [0.0, 0.0, 1.0],
                ref_axis: [1.0, 0.0, 0.0],
                label: "top".to_owned(),
            },
            TopologyAnchor::new("rig/lid#1", [0.0, 0.0, -1.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "bot"),
            MateKind::Distance { value: gap },
        )?
        .mate(
            "m_rev",
            TopologyAnchor::new("rig/lid#1", [4.0, 0.0, 1.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "pivot"),
            TopologyAnchor::new("rig/link#1", [0.0, 0.0, -1.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "hub"),
            MateKind::Revolute { angle: derived_angle },
        )?;
    for i in 0..1 {
        asm = asm
            .place(&format!("pin_{i}"), Placement::origin(), 1)?
            .mate(
                &format!("m_pin_{i}"),
                TopologyAnchor::new("rig/base#1", [0.0, 0.0, 2.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "p"),
                TopologyAnchor::new(&format!("rig/pin_{i}#1"), [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "c"),
                MateKind::Slider { offset: 2.5 },
            )?;
    }
    Ok(asm)
}
"#;

    let eval = eval_rust_dsl(source).expect("mate DSL evaluation must succeed");
    assert_eq!(eval.assemblies.len(), 1);
    assert_eq!(eval.assemblies[0].mates().len(), 3);

    // Check solved placements match `emit_with_assemblies`.
    let manifest = Manifest::parse("[project]\nname = \"base\"\nunits = \"mm\"\n").unwrap();
    let expected_doc = emit_with_assemblies(&eval.parts, &eval.assemblies, &manifest).unwrap();
    assert_eq!(eval.document.program.len(), expected_doc.program.len());

    let lid_idx = eval
        .document
        .program
        .iter()
        .position(|r| r.id == "rig/lid#1")
        .expect("rig/lid#1");
    // base z=0, parent origin z=2, Distance=5, child origin z=-1 => lid z = 2 + 5 - (-1) = 8.0
    assert!((eval.document.program[lid_idx].params["x"].as_f64().unwrap() - 10.0).abs() < 1e-6);
    assert!((eval.document.program[lid_idx].params["y"].as_f64().unwrap() - (-4.0)).abs() < 1e-6);
    assert!((eval.document.program[lid_idx].params["z"].as_f64().unwrap() - 8.0).abs() < 1e-6);
    // Mate-driven child occurrence coordinates are FormulaLocked.
    assert!(matches!(
        eval.binding(lid_idx, "z"),
        Some(AstOwnership::FormulaLocked { value, .. }) if (*value - 8.0).abs() < 1e-6
    ));

    let mate_indices: Vec<usize> = eval
        .document
        .program
        .iter()
        .enumerate()
        .filter(|(_, r)| r.command == MATE)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(mate_indices.len(), 3);

    // Every numeric field on `doc.mate` records is classified in `AstBindingMap`.
    for &idx in &mate_indices {
        let mut nums = Vec::new();
        collect_json_numbers(&eval.document.program[idx].params, "", &mut nums);
        for (key, val) in nums {
            let own = eval
                .binding(idx, &key)
                .unwrap_or_else(|| panic!("missing AstBindingMap for ({idx}, {key})"));
            assert!((own.value() - val).abs() < 1e-6);
        }
    }

    // Ownership checks: SingleVar (`gap`), FormulaLocked (`derived_angle`), LoopLocked (`m_pin_0`).
    let gap_own = eval
        .binding(mate_indices[0], "kind.value")
        .expect("kind.value ownership");
    assert!(matches!(
        gap_own,
        AstOwnership::SingleVar { name, value, .. } if name == "gap" && (*value - 5.0).abs() < 1e-9
    ));
    assert!(matches!(
        eval.binding(mate_indices[1], "kind.angle"),
        Some(AstOwnership::FormulaLocked { value, .. }) if (*value - 45.0).abs() < 1e-9
    ));
    assert!(matches!(
        eval.binding(mate_indices[2], "kind.offset"),
        Some(AstOwnership::LoopLocked { .. })
    ));

    // Rewriting `SingleVar` (`gap = 5.0` -> `12.0`) updates `doc.mate` AND re-solves `rig/lid#1` AND `rig/link#1`!
    let rewritten = rewrite_ast_binding(source, gap_own, 12.0).expect("rewrite SingleVar mate gap");
    assert!(rewritten.contains("let gap: f64 = 12.0;"));
    let re_eval = eval_rust_dsl(&rewritten).expect("re-eval after mate edit");
    assert!(
        (re_eval.document.program[lid_idx].params["z"]
            .as_f64()
            .unwrap()
            - 15.0)
            .abs()
            < 1e-6
    );
    assert!(
        (re_eval.document.program[mate_indices[1]].params["kind"]["angle"]
            .as_f64()
            .unwrap()
            - 108.0)
            .abs()
            < 1e-6
    );

    // Round-trip `lift_document` -> `eval_rust_dsl` preserves all mate records & numeric fields.
    let lifted = lift_document(&eval.document);
    assert!(lifted.is_complete(), "unlifted: {:?}", lifted.unlifted);
    let round_trip = eval_rust_dsl(&lifted.source).expect("round-trip eval_rust_dsl");
    assert_eq!(
        round_trip.document.program.len(),
        eval.document.program.len()
    );
    let rt_mates: Vec<_> = round_trip
        .document
        .program
        .iter()
        .filter(|r| r.command == MATE)
        .collect();
    assert_eq!(rt_mates.len(), 3);
    assert!((rt_mates[0].params["kind"]["value"].as_f64().unwrap() - 5.0).abs() < 1e-9);
    assert!((rt_mates[1].params["kind"]["angle"].as_f64().unwrap() - 45.0).abs() < 1e-9);
    assert!((rt_mates[2].params["kind"]["offset"].as_f64().unwrap() - 2.5).abs() < 1e-9);

    // Cycle refusal inside `eval_rust_dsl`.
    let cyclic = r#"use cadio_design::{Assembly, MateKind, Placement, TopologyAnchor};

pub fn bad() -> Result<Assembly, String> {
    let a = TopologyAnchor::new("bad/p#1", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "a");
    let b = TopologyAnchor::new("bad/q#1", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "b");
    Assembly::new("bad")
        .place("p", Placement::origin(), 1)?
        .place("q", Placement::origin(), 1)?
        .mate("m1", a, b, MateKind::Coincident)?
        .mate("m2", b, a, MateKind::Coincident)
}
"#;
    let err = eval_rust_dsl(cyclic).expect_err("cyclic mate DSL must refuse");
    assert!(err.message.contains("cycle"), "got {err}");
}

#[test]
fn a_long_builder_chain_preserves_every_argument_and_its_source_order() {
    use std::fmt::Write;
    let mut source =
        String::from("use cadio_design::Part; pub fn shaft() -> Part { Part::new(\"shaft\")");
    for i in 0..256 {
        writeln!(source, ".param(\"dim_{i}\", \"{}\")", i + 1).expect("write method");
    }
    source.push_str(".cylinder(\"outer\",3.0,5.0).cylinder(\"bore\",1.0,6.0).subtract(\"tube\",\"outer\",\"bore\") }");
    let doc = eval_rust_dsl(&source)
        .expect("evaluate the full chain")
        .document;
    assert_eq!(doc.parameters.len(), 256);
    for i in 0..256 {
        assert_eq!(doc.parameters[&format!("dim_{i}")], (i + 1).to_string());
    }
    assert_eq!(doc.program.last().expect("tube").command, BOOLEAN);
}
