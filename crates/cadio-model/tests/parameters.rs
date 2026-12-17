#![allow(clippy::expect_used, reason = "test fixtures")]
use std::collections::BTreeMap;

use cadio_model::{
    Document, DocumentError, DocumentId, ExpressionError, Record, Unit, apply_binding,
    evaluate_expression, evaluate_parameters, parse_binding_target, referenced_identifiers,
};
use serde_json::json;

#[test]
fn empty_parameters_and_bindings_stay_byte_identical() {
    let mut document = Document::new(
        DocumentId::new("fx-compat").expect("id"),
        "Fixture",
        Unit::Millimetre,
    );
    document.push(
        Record::new("f1", "doc.create_body", json!({"size": 100, "width": 40}))
            .resolving("edges", ["e1".to_owned(), "e2".to_owned()]),
    );

    let expected_text = concat!(
        "# cadio-document 2\n",
        "! id fx-compat\n",
        "! name Fixture\n",
        "! units mm\n",
        "+ f1 doc.create_body {\"size\":100,\"width\":40} -> {\"edges\":[\"e1\",\"e2\"]}\n",
    );
    assert_eq!(document.to_text(), expected_text);

    let parsed = Document::parse(expected_text).expect("parses");
    assert!(parsed.parameters.is_empty());
    assert!(parsed.bindings.is_empty());
    assert_eq!(parsed.to_text(), expected_text);
    assert_eq!(parsed.digest(), document.digest());
}

#[test]
fn expression_precedence_unary_and_literals() {
    let mut vars = BTreeMap::new();
    vars.insert("x".to_owned(), 3.0);
    vars.insert("y".to_owned(), 4.0);

    assert_eq!(evaluate_expression("1 + 2 * 3 - 4 / 2", &vars), Ok(5.0));
    assert_eq!(evaluate_expression("(1 + 2) * (3 - 4 / 2)", &vars), Ok(3.0));
    assert_eq!(evaluate_expression("-x + +y * 2", &vars), Ok(5.0));
    assert_eq!(evaluate_expression("--x", &vars), Ok(3.0));
    assert_eq!(evaluate_expression(".5 + 1.5 + 1e2", &vars), Ok(102.0));
    assert_eq!(evaluate_expression("2.5e-1 * 4.", &vars), Ok(1.0));
}

#[test]
fn expression_constants_and_all_supported_functions() {
    let vars = BTreeMap::new();
    let pi = std::f64::consts::PI;

    let close = |actual: f64, expected: f64| {
        assert!(
            (actual - expected).abs() < 1e-12,
            "expected {expected}, got {actual}"
        );
    };

    close(evaluate_expression("pi", &vars).unwrap(), pi);
    close(evaluate_expression("PI", &vars).unwrap(), pi);
    close(evaluate_expression("abs(-7.5)", &vars).unwrap(), 7.5);
    close(evaluate_expression("min(9, 4)", &vars).unwrap(), 4.0);
    close(evaluate_expression("max(9, 4)", &vars).unwrap(), 9.0);
    close(evaluate_expression("sqrt(81)", &vars).unwrap(), 9.0);
    close(evaluate_expression("sin(pi / 6)", &vars).unwrap(), 0.5);
    close(evaluate_expression("cos(PI / 3)", &vars).unwrap(), 0.5);
    close(evaluate_expression("tan(pi / 4)", &vars).unwrap(), 1.0);
    close(evaluate_expression("asin(0.5)", &vars).unwrap(), pi / 6.0);
    close(evaluate_expression("acos(0.5)", &vars).unwrap(), pi / 3.0);
    close(evaluate_expression("atan(1)", &vars).unwrap(), pi / 4.0);
    close(evaluate_expression("atan2(1, 1)", &vars).unwrap(), pi / 4.0);
    close(evaluate_expression("floor(3.9)", &vars).unwrap(), 3.0);
    close(evaluate_expression("ceil(3.1)", &vars).unwrap(), 4.0);
    close(evaluate_expression("round(3.6)", &vars).unwrap(), 4.0);
    close(evaluate_expression("pow(2, 5)", &vars).unwrap(), 32.0);
    close(evaluate_expression("to_rad(180)", &vars).unwrap(), pi);
    close(evaluate_expression("to_deg(pi / 2)", &vars).unwrap(), 90.0);
}

#[test]
fn referenced_identifiers_excludes_constants_and_functions() {
    let refs = referenced_identifiers("2 * pi * radius + sin(angle) + radius + PI")
        .expect("valid expression");
    assert_eq!(refs, vec!["radius".to_owned(), "angle".to_owned()]);

    assert!(matches!(
        referenced_identifiers("1 + "),
        Err(ExpressionError::Syntax { .. })
    ));
}

#[test]
fn expression_errors_are_classified_cleanly() {
    let vars = BTreeMap::new();

    assert_eq!(
        evaluate_expression("10 / (2 - 2)", &vars),
        Err(ExpressionError::DivisionByZero)
    );
    assert_eq!(
        evaluate_expression("sqrt(-1)", &vars),
        Err(ExpressionError::NonFiniteResult)
    );
    assert_eq!(
        evaluate_expression("asin(2)", &vars),
        Err(ExpressionError::NonFiniteResult)
    );
    assert_eq!(
        evaluate_expression("pow(10, 400)", &vars),
        Err(ExpressionError::NonFiniteResult)
    );
    assert_eq!(
        evaluate_expression("missing_var + 1", &vars),
        Err(ExpressionError::UnknownIdentifier {
            name: "missing_var".to_owned(),
        })
    );
    assert_eq!(
        evaluate_expression("bogus(1)", &vars),
        Err(ExpressionError::UnknownFunction {
            name: "bogus".to_owned(),
        })
    );
    assert_eq!(
        evaluate_expression("atan2(1)", &vars),
        Err(ExpressionError::ArityMismatch {
            name: "atan2".to_owned(),
            expected: 2,
            found: 1,
        })
    );
    assert!(matches!(
        evaluate_expression("2x", &vars),
        Err(ExpressionError::Syntax { .. })
    ));
}

#[test]
fn topological_parameter_evaluation_and_cycle_detection() {
    let mut params = BTreeMap::new();
    // Reverse alphabetical dependency order to verify topological resolution.
    params.insert("a_total".to_owned(), "b_inner + c_base * 2".to_owned());
    params.insert("b_inner".to_owned(), "sqrt(c_base) * 5".to_owned());
    params.insert("c_base".to_owned(), "16".to_owned());

    let evaluated = evaluate_parameters(&params).expect("topological evaluation");
    assert_eq!(evaluated["c_base"], 16.0);
    assert_eq!(evaluated["b_inner"], 20.0);
    assert_eq!(evaluated["a_total"], 52.0);

    // Self-reference cycle
    let mut self_cycle = BTreeMap::new();
    self_cycle.insert("w".to_owned(), "w + 1".to_owned());
    assert_eq!(
        evaluate_parameters(&self_cycle),
        Err(ExpressionError::Cycle {
            chain: vec!["w".to_owned(), "w".to_owned()],
        })
    );

    // Indirect cycle
    let mut indirect = BTreeMap::new();
    indirect.insert("a".to_owned(), "b * 2".to_owned());
    indirect.insert("b".to_owned(), "c + 1".to_owned());
    indirect.insert("c".to_owned(), "a - 3".to_owned());
    assert_eq!(
        evaluate_parameters(&indirect),
        Err(ExpressionError::Cycle {
            chain: vec![
                "a".to_owned(),
                "b".to_owned(),
                "c".to_owned(),
                "a".to_owned(),
            ],
        })
    );
}

#[test]
fn binding_targets_and_nested_json_paths() {
    assert_eq!(parse_binding_target("h1.width"), Some(("h1", "width")));
    assert_eq!(
        parse_binding_target("h2.constraints[2].value"),
        Some(("h2", "constraints[2].value"))
    );
    assert_eq!(parse_binding_target("h1"), None);
    assert_eq!(parse_binding_target(".width"), None);
    assert_eq!(parse_binding_target("h1."), None);

    let mut rec = Record::new(
        "h2",
        "sketch.constrain",
        json!({
            "width": 10.0,
            "below": 5.0,
            "constraints": [
                {"kind": "horizontal", "value": 0.0},
                {"kind": "vertical", "value": 0.0},
                {"kind": "distance", "value": 12.0}
            ],
            "points": [[1.0, 2.0], [3.0, 4.0]]
        }),
    );

    apply_binding(&mut rec, "width", 42.5).expect("top-level width");
    apply_binding(&mut rec, "below", 0.0).expect("top-level below");
    apply_binding(&mut rec, "constraints[2].value", 88.0).expect("nested constraint value");
    apply_binding(&mut rec, "points[1][0]", -9.5).expect("nested 2d array point");

    assert_eq!(rec.params["width"], json!(42.5));
    assert_eq!(rec.params["below"], json!(0.0));
    assert_eq!(rec.params["constraints"][2]["value"], json!(88.0));
    assert_eq!(rec.params["points"][1][0], json!(-9.5));

    assert!(matches!(
        apply_binding(&mut rec, "missing_field", 1.0),
        Err(ExpressionError::InvalidTarget { .. })
    ));
    assert!(matches!(
        apply_binding(&mut rec, "constraints[5].value", 1.0),
        Err(ExpressionError::InvalidTarget { .. })
    ));
    assert!(matches!(
        apply_binding(&mut rec, "points[1][2]", 1.0),
        Err(ExpressionError::InvalidTarget { .. })
    ));
    assert!(matches!(
        apply_binding(&mut rec, "constraints[0].missing", 1.0),
        Err(ExpressionError::InvalidTarget { .. })
    ));
    assert!(matches!(
        apply_binding(&mut rec, "width[0]", 1.0),
        Err(ExpressionError::InvalidTarget { .. })
    ));
    assert!(matches!(
        apply_binding(&mut rec, "constraints[-1].value", 1.0),
        Err(ExpressionError::InvalidTarget { .. })
    ));
}

#[test]
fn document_parameters_and_bindings_round_trip_and_resolve() {
    let mut doc = Document::new(
        DocumentId::new("plate-01").expect("id"),
        "Parametric plate",
        Unit::Millimetre,
    );
    doc.parameters
        .insert("width".to_owned(), "base * 2".to_owned());
    doc.parameters.insert("base".to_owned(), "25".to_owned());
    doc.bindings
        .insert("h1.width".to_owned(), "width + 10".to_owned());
    doc.bindings.insert(
        "h2.constraints[2].value".to_owned(),
        "sqrt(base) * 3".to_owned(),
    );
    doc.push(Record::new(
        "h1",
        "box.create",
        json!({"width": 1.0, "height": 20.0}),
    ));
    doc.push(Record::new(
        "h2",
        "sketch.constrain",
        json!({
            "constraints": [
                {"kind": "coincident"},
                {"kind": "parallel"},
                {"kind": "distance", "value": 1.0}
            ]
        }),
    ));

    let text = doc.to_text();
    let expected_order = concat!(
        "# cadio-document 2\n",
        "! id plate-01\n",
        "! name Parametric plate\n",
        "! units mm\n",
        "! param base = 25\n",
        "! param width = base * 2\n",
        "! bind h1.width = width + 10\n",
        "! bind h2.constraints[2].value = sqrt(base) * 3\n",
    );
    assert!(text.starts_with(expected_order), "{text}");

    let mut reparsed = Document::parse(&text).expect("round-trips");
    assert_eq!(reparsed, doc);
    assert_eq!(reparsed.digest(), doc.digest());

    let evaluated = reparsed.evaluate_parameters().expect("params evaluate");
    assert_eq!(evaluated["base"], 25.0);
    assert_eq!(evaluated["width"], 50.0);

    let resolved = reparsed.resolve_bindings().expect("bindings resolve");
    assert_eq!(resolved["h1.width"], 60.0);
    assert_eq!(resolved["h2.constraints[2].value"], 15.0);
    assert_eq!(reparsed.program[0].params["width"], json!(60.0));
    assert_eq!(
        reparsed.program[1].params["constraints"][2]["value"],
        json!(15.0)
    );
}

#[test]
fn document_parse_rejects_invalid_param_and_bind_lines() {
    let bad_param_name = "# cadio-document 2\n! id a\n! name b\n! units mm\n! param 1bad = 10\n";
    assert_eq!(
        Document::parse(bad_param_name).expect_err("invalid identifier"),
        DocumentError::InvalidValue {
            what: "parameter name",
            line: 5,
        }
    );

    let missing_eq = "# cadio-document 2\n! id a\n! name b\n! units mm\n! param width 10\n";
    assert!(matches!(
        Document::parse(missing_eq),
        Err(DocumentError::Malformed { line: 5, .. })
    ));

    let bad_expr = "# cadio-document 2\n! id a\n! name b\n! units mm\n! param width = 10 +\n";
    assert!(matches!(
        Document::parse(bad_expr),
        Err(DocumentError::Malformed { line: 5, .. })
    ));

    let bad_bind_target = "# cadio-document 2\n! id a\n! name b\n! units mm\n! bind h1 = 10\n";
    assert_eq!(
        Document::parse(bad_bind_target).expect_err("invalid target"),
        DocumentError::InvalidValue {
            what: "binding target",
            line: 5,
        }
    );

    let bad_bind_path =
        "# cadio-document 2\n! id a\n! name b\n! units mm\n! bind h1.arr[-1] = 10\n";
    assert_eq!(
        Document::parse(bad_bind_path).expect_err("invalid path"),
        DocumentError::InvalidValue {
            what: "binding target",
            line: 5,
        }
    );
}

#[test]
fn resolve_bindings_is_atomic_when_a_later_binding_fails() {
    let mut doc = Document::new(
        DocumentId::new("atomic").expect("id"),
        "Atomic test",
        Unit::Millimetre,
    );
    doc.parameters.insert("w".to_owned(), "50".to_owned());
    doc.bindings.insert("a_ok.width".to_owned(), "w".to_owned());
    doc.bindings
        .insert("z_bad.missing".to_owned(), "w".to_owned());
    doc.push(Record::new("a_ok", "box.create", json!({"width": 10.0})));

    let err = doc.resolve_bindings().expect_err("missing target fails");
    assert!(matches!(err, ExpressionError::InvalidTarget { .. }));
    assert_eq!(
        doc.program[0].params["width"],
        json!(10.0),
        "failed resolution must leave program untouched"
    );
}

#[test]
fn configurations_round_trip_and_cascade_through_bindings() {
    let mut doc = Document::new(
        DocumentId::new("cfg-plate").expect("id"),
        "Configured plate",
        Unit::Millimetre,
    );
    doc.parameters.insert("base".to_owned(), "20".to_owned());
    doc.parameters
        .insert("width".to_owned(), "base * 2".to_owned());
    doc.bindings
        .insert("h1.width".to_owned(), "width + 5".to_owned());
    doc.push(Record::new(
        "h1",
        "doc.create_body",
        json!({"width": 10.0, "height": 20.0}),
    ));

    let mut standard = BTreeMap::new();
    standard.insert("base".to_owned(), 20.0);
    doc.configurations
        .insert("default".to_owned(), Default::default());
    doc.configurations.insert(
        "standard".to_owned(),
        cadio_model::Configuration {
            parameters: standard,
            description: None,
        },
    );

    let mut heavy = BTreeMap::new();
    heavy.insert("base".to_owned(), 35.0);
    doc.configurations.insert(
        "heavy-duty".to_owned(),
        cadio_model::Configuration {
            parameters: heavy,
            description: None,
        },
    );
    doc.active_configuration = Some("heavy-duty".to_owned());

    let text = doc.to_text();
    let expected = concat!(
        "# cadio-document 2\n",
        "! id cfg-plate\n",
        "! name Configured plate\n",
        "! units mm\n",
        "! param base = 20\n",
        "! param width = base * 2\n",
        "! bind h1.width = width + 5\n",
        "! config default\n",
        "! config heavy-duty base=35\n",
        "! config standard base=20\n",
        "! active_config heavy-duty\n",
        "+ h1 doc.create_body {\"height\":20.0,\"width\":10.0}\n",
    );
    assert_eq!(text, expected);

    let mut reparsed = Document::parse(&text).expect("round-trips");
    assert_eq!(reparsed, doc);
    assert_eq!(reparsed.digest(), doc.digest());

    let evaluated = reparsed
        .evaluate_parameters()
        .expect("active configuration overrides base");
    assert_eq!(evaluated["base"], 35.0);
    assert_eq!(evaluated["width"], 70.0);

    let resolved = reparsed
        .resolve_bindings()
        .expect("bindings resolve with active configuration");
    assert_eq!(resolved["h1.width"], 75.0);
    assert_eq!(reparsed.program[0].params["width"], json!(75.0));

    // Empty overrides config keeps base parameters untouched.
    reparsed.active_configuration = Some("default".to_owned());
    let base_eval = reparsed.evaluate_parameters().expect("default config");
    assert_eq!(base_eval["base"], 20.0);
    assert_eq!(base_eval["width"], 40.0);

    // Unknown active_configuration in memory is refused cleanly.
    reparsed.active_configuration = Some("missing".to_owned());
    assert!(matches!(
        reparsed.evaluate_parameters(),
        Err(ExpressionError::InvalidTarget { .. })
    ));
}

#[test]
fn document_parse_rejects_malformed_config_and_active_config_lines() {
    let bad_name = "# cadio-document 2\n! id a\n! name b\n! units mm\n! config bad$name w=10\n";
    assert_eq!(
        Document::parse(bad_name).expect_err("invalid config name"),
        DocumentError::InvalidValue {
            what: "configuration name",
            line: 5,
        }
    );

    let missing_eq = "# cadio-document 2\n! id a\n! name b\n! units mm\n! config std w\n";
    assert!(matches!(
        Document::parse(missing_eq),
        Err(DocumentError::Malformed { line: 5, .. })
    ));

    let bad_param_ident =
        "# cadio-document 2\n! id a\n! name b\n! units mm\n! config std 1bad=10\n";
    assert_eq!(
        Document::parse(bad_param_ident).expect_err("invalid override ident"),
        DocumentError::InvalidValue {
            what: "configuration parameter name",
            line: 5,
        }
    );

    let non_finite = "# cadio-document 2\n! id a\n! name b\n! units mm\n! config std w=NaN\n";
    assert_eq!(
        Document::parse(non_finite).expect_err("non-finite override"),
        DocumentError::InvalidValue {
            what: "configuration parameter value",
            line: 5,
        }
    );

    let undeclared_active =
        "# cadio-document 2\n! id a\n! name b\n! units mm\n! active_config ghost\n";
    assert!(matches!(
        Document::parse(undeclared_active),
        Err(DocumentError::Malformed { line: 5, .. })
    ));

    let duplicate_config =
        "# cadio-document 2\n! id a\n! name b\n! units mm\n! config std w=1\n! config std w=2\n";
    assert!(matches!(
        Document::parse(duplicate_config),
        Err(DocumentError::Malformed { line: 6, .. })
    ));
}
