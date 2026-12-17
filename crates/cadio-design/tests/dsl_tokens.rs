#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_design::{
    AstOwnership, DslToken, DslTokenKind, eval_rust_dsl, lift_document, rewrite_ast_binding,
    tokenize_rust_dsl,
};
use cadio_model::Document;

fn assert_contiguous_round_trip(source: &str) -> Vec<DslToken> {
    let tokens = tokenize_rust_dsl(source);
    if source.is_empty() {
        assert!(tokens.is_empty());
        return tokens;
    }

    assert_eq!(tokens.first().expect("first").start, 0);
    assert_eq!(tokens.last().expect("last").end, source.len());

    let mut expected_start = 0usize;
    let mut reconstructed = String::with_capacity(source.len());
    for tok in &tokens {
        assert_eq!(tok.start, expected_start, "gap/overlap at {:?}", tok);
        assert!(tok.start < tok.end, "empty token at {:?}", tok);
        assert!(source.is_char_boundary(tok.start));
        assert!(source.is_char_boundary(tok.end));
        assert_eq!(tok.len(), tok.end - tok.start);
        assert_eq!(tok.range(), tok.start..tok.end);
        assert!(!tok.is_empty());
        reconstructed.push_str(tok.slice(source));
        expected_start = tok.end;
    }
    assert_eq!(expected_start, source.len());
    assert_eq!(reconstructed, source);
    assert_eq!(tokens, tokenize_rust_dsl(source), "must be deterministic");
    tokens
}

fn pairs(source: &str) -> Vec<(DslTokenKind, &str)> {
    assert_contiguous_round_trip(source)
        .into_iter()
        .map(|t| (t.kind, t.slice(source)))
        .collect()
}

#[test]
fn empty_and_whitespace_inputs_tokenize_contiguously() {
    assert!(assert_contiguous_round_trip("").is_empty());
    assert_eq!(
        pairs("  \t\r\n  "),
        vec![(DslTokenKind::Whitespace, "  \t\r\n  ")]
    );
}

#[test]
fn classifies_comments_strings_numbers_keywords_and_builders_across_l1_l2_l3() {
    let source = r####"//! Doc header — αβγ
use cadio_design::{
    Assembly, Circle, Cylinder, Interval, Mate, Material, Occurrence, Part, Placement, Plane,
    Plate, Sketch, mm,
};
use cadio_model::commands::{BooleanParams, Command, CreateBodyParams};

/// Builds a bracket part.
pub fn bracket() -> Result<Part, String> {
    /* outer /* nested comment */ still comment */
    let mut width: f64 = 1_000.0;
    let count = 42usize;
    let tol = 1e-3;
    let half = 12.5;
    let hex = 0xff_u16;
    let flag = true;
    let raw = r#"hello "world" \"#;
    let escaped = "line1\n\"quoted\"\\";
    let ch = '\'';
    let bytes = br#"abc"#;
    let _c = Plate::new("p");
    let _k = Interval::exact(1.0);
    let _mat = Material::default();
    let _m = Mate::coincident("a", "b");
    let _o = Occurrence::new("part");
    let _cyl = Cylinder::new(5.0, 10.0);
    let _cir = Circle::new(2.0);
    for i in 0..3 {
        if i == 1 {
            continue;
        } else if false {
            break;
        }
    }
    let _l3 = Command::Boolean(BooleanParams {
        a: "x".to_owned(),
        b: "y".to_owned(),
        operation: "union".to_owned(),
        ..Default::default()
    });
    let _b = CreateBodyParams { width: 10.0, ..Default::default() };
    Ok(Part::new("bracket").box_("b1", width, half, tol, 2.0))
}
"####;

    let tokens = assert_contiguous_round_trip(source);
    let by_kind = |kind: DslTokenKind| -> Vec<&str> {
        tokens
            .iter()
            .filter(|t| t.kind == kind)
            .map(|t| t.slice(source))
            .collect()
    };

    let comments = by_kind(DslTokenKind::Comment);
    assert_eq!(
        comments,
        vec![
            "//! Doc header — αβγ",
            "/// Builds a bracket part.",
            "/* outer /* nested comment */ still comment */",
        ]
    );

    let strings = by_kind(DslTokenKind::String);
    assert!(strings.contains(&r###"r#"hello "world" \"#"###));
    assert!(strings.contains(&r#""line1\n\"quoted\"\\""#));
    assert!(strings.contains(&r"'\''"));
    assert!(strings.contains(&r###"br#"abc"#"###));

    let numbers = by_kind(DslTokenKind::Number);
    assert_eq!(
        numbers,
        vec![
            "1_000.0", "42usize", "1e-3", "12.5", "0xff_u16", "1.0", "5.0", "10.0", "2.0", "0",
            "3", "1", "10.0", "2.0",
        ]
    );

    let keywords = by_kind(DslTokenKind::Keyword);
    for kw in [
        "use", "pub", "fn", "let", "mut", "true", "for", "in", "if", "continue", "else", "false",
        "break",
    ] {
        assert!(keywords.contains(&kw), "missing keyword `{kw}`");
    }

    let types = by_kind(DslTokenKind::TypeOrBuilder);
    for ty in [
        "Assembly",
        "Circle",
        "Cylinder",
        "Interval",
        "Mate",
        "Material",
        "Occurrence",
        "Part",
        "Placement",
        "Plane",
        "Plate",
        "Sketch",
        "BooleanParams",
        "Command",
        "CreateBodyParams",
        "Result",
        "String",
        "f64",
        "Default",
        "Ok",
    ] {
        assert!(types.contains(&ty), "missing TypeOrBuilder `{ty}`");
    }

    let idents = by_kind(DslTokenKind::Identifier);
    for id in ["mm", "bracket", "width", "box_", "to_owned"] {
        assert!(idents.contains(&id), "missing Identifier `{id}`");
    }
    assert!(!idents.contains(&"Part"));
    assert!(!idents.contains(&"let"));

    let ops = by_kind(DslTokenKind::Operator);
    for op in ["::", "->", "..", "==", "{", "}", "(", ")", ";", "="] {
        assert!(ops.contains(&op), "missing Operator `{op}`");
    }
}

#[test]
fn handles_partially_edited_unclosed_constructs_and_utf8_safely() {
    for broken in [
        "let s = \"unclosed UTF-8 αβγ 📐",
        "let r = r##\"unclosed raw #\"",
        "/* outer /* inner */ unclosed — π",
        "let x = 'a; // lifetime-like prefix before comment",
        "fn partial(r#type: f64) -> Part { let x = 1..=4; let y = 2.; ",
    ] {
        let tokens = assert_contiguous_round_trip(broken);
        assert!(!tokens.is_empty());
    }

    assert_eq!(
        pairs("fn f<'a>() { let c = 'α'; }"),
        vec![
            (DslTokenKind::Keyword, "fn"),
            (DslTokenKind::Whitespace, " "),
            (DslTokenKind::Identifier, "f"),
            (DslTokenKind::Operator, "<"),
            (DslTokenKind::Operator, "'"),
            (DslTokenKind::Identifier, "a"),
            (DslTokenKind::Operator, ">"),
            (DslTokenKind::Operator, "("),
            (DslTokenKind::Operator, ")"),
            (DslTokenKind::Whitespace, " "),
            (DslTokenKind::Operator, "{"),
            (DslTokenKind::Whitespace, " "),
            (DslTokenKind::Keyword, "let"),
            (DslTokenKind::Whitespace, " "),
            (DslTokenKind::Identifier, "c"),
            (DslTokenKind::Whitespace, " "),
            (DslTokenKind::Operator, "="),
            (DslTokenKind::Whitespace, " "),
            (DslTokenKind::String, "'α'"),
            (DslTokenKind::Operator, ";"),
            (DslTokenKind::Whitespace, " "),
            (DslTokenKind::Operator, "}"),
        ]
    );
}

#[test]
fn preserves_ast_binding_map_spans_and_strict_ast_ownership() {
    let source = r#"use cadio_design::{Part, mm};

pub fn bracket() -> Part {
    // DirectLiteral, SingleVar, FormulaLocked, and LoopLocked mix
    let base_w = 40.0;
    let derived_h = base_w * 0.5;
    let mut part = Part::new("bracket")
        .box_("b1", base_w, derived_h, 2.5, 3.0);
    for i in 0..2 {
        part = part.cut_hole_at(&format!("h_{i}"), "b1", (i as f64) * 5.0, 0.0, 1.5);
    }
    part
}
"#;

    let tokens = assert_contiguous_round_trip(source);
    let eval_before = eval_rust_dsl(source).expect("eval");
    assert_eq!(eval_before.document.program[0].params["width"], 40.0);

    // DirectLiteral (`3.0` on `above`) aligns with a `Number` token at identical byte offsets.
    let above_own = eval_before.binding(0, "above").expect("above binding");
    let (direct_start, direct_end) = match above_own {
        AstOwnership::DirectLiteral {
            byte_start,
            byte_end,
            ..
        } => (*byte_start, *byte_end),
        other => panic!("expected DirectLiteral, got {other:?}"),
    };
    assert_eq!(&source[direct_start..direct_end], "3.0");
    assert!(tokens.iter().any(|t| {
        t.kind == DslTokenKind::Number && t.start == direct_start && t.end == direct_end
    }));

    // SingleVar (`40.0` on `base_w`) aligns with a `Number` token at identical byte offsets.
    let width_own = eval_before.binding(0, "width").expect("width binding");
    let (var_start, var_end) = match width_own {
        AstOwnership::SingleVar {
            byte_start,
            byte_end,
            ..
        } => (*byte_start, *byte_end),
        other => panic!("expected SingleVar, got {other:?}"),
    };
    assert_eq!(&source[var_start..var_end], "40.0");
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == DslTokenKind::Number && t.start == var_start && t.end == var_end)
    );

    // FormulaLocked (`derived_h`) and LoopLocked (`h_0`) remain locked and refused.
    let height_own = eval_before.binding(0, "height").expect("height binding");
    assert!(matches!(height_own, AstOwnership::FormulaLocked { .. }));
    assert!(rewrite_ast_binding(source, height_own, 99.0).is_err());

    let hole_own = eval_before.binding(1, "radius").expect("loop hole radius");
    assert!(matches!(hole_own, AstOwnership::LoopLocked { .. }));
    assert!(rewrite_ast_binding(source, hole_own, 2.0).is_err());

    // Writable bindings rewrite cleanly and re-tokenize deterministically.
    let rewritten = rewrite_ast_binding(source, width_own, 55.0).expect("rewrite SingleVar");
    let tokens_after = assert_contiguous_round_trip(&rewritten);
    assert!(tokens_after.iter().any(|t| {
        t.kind == DslTokenKind::Number && t.slice(&rewritten) == "55.0" && t.start == var_start
    }));

    // Also verify tokenizer on lifted document source from a benchmark.
    let raw = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/benchmarks/nema17_bracket.cadio"),
    )
    .expect("read nema17_bracket.cadio");
    let doc = Document::parse(&raw).expect("parse benchmark");
    let lifted = lift_document(&doc);
    let lifted_tokens = assert_contiguous_round_trip(&lifted.source);
    let eval_lifted = eval_rust_dsl(&lifted.source).expect("eval lifted");
    for link in &lifted.literal_links {
        assert_eq!(&lifted.source[link.byte_start..link.byte_end], link.literal);
        let num_start = if link.literal.starts_with('-') {
            link.byte_start + 1
        } else {
            link.byte_start
        };
        assert!(lifted_tokens.iter().any(|t| {
            t.kind == DslTokenKind::Number && t.start == num_start && t.end == link.byte_end
        }));
    }
    assert!(!eval_lifted.bindings.is_empty());
}
