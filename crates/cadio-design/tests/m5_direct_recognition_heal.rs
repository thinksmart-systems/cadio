#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::collections::BTreeMap;

use cadio_design::{
    AstOwnership, Cache, DefeatureMode, DslTokenKind, EditError, Part, ReplaceSurface,
    eval_rust_dsl, eval_rust_dsl_with_overrides, lift_document, rewrite_ast_binding,
    tokenize_rust_dsl,
};
use cadio_kernel::mass;
use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, tessellate};
use cadio_model::commands::{
    Command, DEFEATURE, DELETE_FACES, DefeatureParams, HEAL, HealParams, MOVE_FACES, OFFSET_FACES,
    REPLACE_FACE, ReplaceFaceParams,
};
use cadio_model::{Body, Sense, Tolerance, Unit};

fn assert_valid_closed_volume(body: &Body) -> f64 {
    validate(body).expect("body validates");
    let tris = tessellate(body, Tolerance::default()).expect("tessellate");
    assert!(is_closed(&tris), "mesh must be closed");
    mass::volume(body)
}

fn assert_contiguous_tokens(source: &str) -> Vec<cadio_design::DslToken> {
    let tokens = tokenize_rust_dsl(source);
    assert_eq!(tokens.first().expect("first token").start, 0);
    assert_eq!(tokens.last().expect("last token").end, source.len());
    let mut cursor = 0usize;
    let mut rebuilt = String::with_capacity(source.len());
    for tok in &tokens {
        assert_eq!(tok.start, cursor, "gap or overlap at {tok:?}");
        assert!(tok.start < tok.end);
        assert!(source.is_char_boundary(tok.start));
        assert!(source.is_char_boundary(tok.end));
        rebuilt.push_str(tok.slice(source));
        cursor = tok.end;
    }
    assert_eq!(cursor, source.len());
    assert_eq!(rebuilt, source);
    tokens
}

#[test]
fn m5_part_builders_lower_with_provenance_and_evaluate_direct_edits() {
    // Box: 20 x 20 x 10 -> volume = 4000.0
    let base = Part::new("direct_box").box_("b", 20.0, 20.0, 5.0, 5.0);
    let base_body = base.body().expect("base box builds");
    let top_face_idx = base_body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .enumerate()
        .find(|(_, f)| {
            matches!(
                base_body.surface(f.surface),
                Some(cadio_model::SurfaceDef::Plane { origin, normal })
                    if (origin.z - 5.0).abs() < 1e-9 && normal.z > 0.99
            )
        })
        .map(|(idx, _)| idx as u64)
        .expect("top face");
    let top_face_id = base_body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .nth(top_face_idx as usize)
        .expect("top face entity")
        .id
        .value();

    // Offset top face outward by +3.0 (by 0-based index), then move by +[0, 0, 2] (by EntityId).
    let direct_part = Part::new("direct_box")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .offset_faces("off", "b", [top_face_idx], 3.0)
        .move_faces("mov", "off", [top_face_id], [0.0, 0.0, 2.0]);

    let doc = direct_part
        .try_program(Unit::Millimetre)
        .expect("valid doc");
    assert_eq!(doc.program[1].command, OFFSET_FACES);
    assert!(doc.program[1].at.is_some());
    assert_eq!(doc.program[2].command, MOVE_FACES);
    assert!(doc.program[2].at.is_some());

    let cache_dir =
        std::env::temp_dir().join(format!("cadio-m5-direct-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    let cache = Cache::new(&cache_dir);

    let first = direct_part
        .body_with(Some(&cache))
        .expect("direct edits build");
    let vol = assert_valid_closed_volume(&first.body);
    assert!(
        (vol - 20.0 * 20.0 * 15.0).abs() < 1e-3,
        "expected volume 6000.0, got {vol}"
    );
    assert_eq!(first.rebuilt, 3);

    // Warm cache hit
    let second = direct_part.body_with(Some(&cache)).expect("warm cache");
    assert_eq!(second.reused, 3);
    assert_eq!(second.rebuilt, 0);

    // Upstream change invalidates downstream direct edits
    let shifted = Part::new("direct_box")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .offset_faces("off", "b", [top_face_idx], 1.0)
        .move_faces("mov", "off", [top_face_id], [0.0, 0.0, 2.0]);
    let third = shifted
        .body_with(Some(&cache))
        .expect("invalidate on distance change");
    assert_eq!(third.reused, 1);
    assert_eq!(third.rebuilt, 2);
    let vol_shifted = assert_valid_closed_volume(&third.body);
    assert!((vol_shifted - 20.0 * 20.0 * 13.0).abs() < 1e-3);
    let _ = std::fs::remove_dir_all(&cache_dir);

    // ReplaceFace via Command::ReplaceFace
    let replaced = Part::new("replace_box")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .feature(
            "rf",
            Command::ReplaceFace(ReplaceFaceParams {
                id: "replace_box/b".to_owned(),
                face: top_face_idx,
                surface: ReplaceSurface::Plane {
                    origin: [0.0, 0.0, 8.0],
                    normal: [0.0, 0.0, 1.0],
                },
                sense: Sense::Forward,
                name: None,
            }),
        )
        .expect("unique")
        .body()
        .expect("replace_face builds");
    let rep_vol = assert_valid_closed_volume(&replaced);
    assert!(
        (rep_vol - 20.0 * 20.0 * 13.0).abs() < 1e-3,
        "expected 5200.0, got {rep_vol}"
    );
}

#[test]
fn m5_delete_faces_defeature_modes_and_heal_evaluate_cleanly() {
    let base_vol = 20.0 * 20.0 * 10.0;

    // 1. Cut through-hole -> defeature_holes restores exact box volume
    let hole_healed = Part::new("hole_defeature")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .cut_hole("h", "b", 3.0)
        .defeature_holes("df", "h")
        .body()
        .expect("defeature_holes builds");
    let hole_vol = assert_valid_closed_volume(&hole_healed);
    assert!((hole_vol - base_vol).abs() < 1e-3);

    // 2. Cut through-hole -> delete_faces on cylindrical hole face restores box volume
    let with_hole = Part::new("hole_del")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .cut_hole("h", "b", 3.0)
        .body()
        .expect("hole builds");
    let hole_cyl_face = with_hole
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .find(|f| {
            matches!(
                with_hole.surface(f.surface),
                Some(cadio_model::SurfaceDef::Cylinder { .. })
            )
        })
        .expect("cylindrical hole face")
        .id
        .value();
    let del_hole = Part::new("hole_del")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .cut_hole("h", "b", 3.0)
        .delete_faces("df", "h", [hole_cyl_face])
        .body()
        .expect("delete_faces on hole builds");
    let del_hole_vol = assert_valid_closed_volume(&del_hole);
    assert!((del_hole_vol - base_vol).abs() < 1e-3);

    // 3. Chamfer edge -> defeature_chamfers restores exact box volume
    let chamfer_healed = Part::new("chamfer_defeature")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .chamfer("ch", "b", [0], 1.5)
        .defeature_chamfers("df", "ch")
        .body()
        .expect("defeature_chamfers builds");
    let ch_vol = assert_valid_closed_volume(&chamfer_healed);
    assert!((ch_vol - base_vol).abs() < 1e-3);

    // 4. The cut removes the pocket volume. Removing the pocket restores it.
    let pocketed = Part::new("pocket_defeature")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .sketch(
            "tool",
            cadio_design::Sketch::on(cadio_design::Plane::XY)
                .at(5.0)
                .closed_loop([[-3.0, -3.0], [3.0, -3.0], [3.0, 3.0], [-3.0, 3.0]])
                .extrude(2.0, 2.0),
        )
        .subtract("pocketed", "b", "tool");
    let cut = pocketed.body().expect("the pocket cuts the top cap");
    assert!((assert_valid_closed_volume(&cut) - (base_vol - 6. * 6. * 2.)).abs() < 1e-9);
    assert_eq!(cut.face_count(), 11);
    let restored = pocketed
        .defeature_pockets("df", "pocketed")
        .body()
        .expect("the pocket is filled");
    assert!((assert_valid_closed_volume(&restored) - base_vol).abs() < 1e-9);
    assert_eq!(restored.face_count(), 6);

    // 5. DefeatureMode::Faces + explicit Heal
    let explicit_healed = Part::new("explicit_defeature_heal")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .cut_hole("h", "b", 3.0)
        .defeature("df", "h", DefeatureMode::Faces, [hole_cyl_face])
        .heal("hl", "df", 1e-3, 1e-6, true, true)
        .body()
        .expect("defeature faces + heal builds");
    let exp_vol = assert_valid_closed_volume(&explicit_healed);
    assert!((exp_vol - base_vol).abs() < 1e-3);
}

#[test]
fn m5_kernel_and_selector_failures_return_structured_refusals() {
    // 1. Cylinder offset collapsing radius to <= 0 returns Refusal on OFFSET_FACES with SourceLocation
    let collapsed = Part::new("collapse")
        .cylinder("c", 5.0, 10.0)
        .offset_faces("off", "c", [0], -6.0)
        .body();
    let err = collapsed.expect_err("collapsing cylinder offset must refuse");
    assert_eq!(err.capability, OFFSET_FACES);
    assert!(err.at.is_some());

    // 2. Deleting a single face of a plain box (unresolvable outer gap) returns Refusal on DELETE_FACES
    let unclosable = Part::new("unclosable")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .delete_faces("del", "b", [0])
        .body();
    let del_err = unclosable.expect_err("ambiguous box face deletion must refuse");
    assert_eq!(del_err.capability, DELETE_FACES);
    assert!(del_err.at.is_some());

    // 3. Out-of-range face selector on defeature returns Refusal on DEFEATURE
    let bad_face = Part::new("bad_face")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .defeature_faces("df", "b", [999])
        .body();
    let df_err = bad_face.expect_err("out-of-range face selector must refuse");
    assert_eq!(df_err.capability, DEFEATURE);
    assert!(df_err.at.is_some());

    // 4. Zero linear_tolerance on DefeatureMode::Holes returns Refusal on DEFEATURE
    let bad_tol = Part::new("bad_tol")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .feature(
            "df",
            Command::Defeature(DefeatureParams {
                id: "bad_tol/b".to_owned(),
                mode: DefeatureMode::Holes,
                faces: Vec::new(),
                linear_tolerance: Some(0.0),
                angular_tolerance: None,
                name: None,
            }),
        )
        .expect("valid schema")
        .body();
    let tol_err = bad_tol.expect_err("zero recognition tolerance must refuse");
    assert_eq!(tol_err.capability, DEFEATURE);
}

#[test]
fn eval_rust_dsl_overrides_ast_ownership_and_rewrite_work_for_m5() {
    let source = r#"use cadio_design::Part;

pub fn m5_part() -> Part {
    let offset_d = 2.5;
    let derived_dx = offset_d * 2.0;
    let mut part = Part::new("m5_part")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .cut_hole("h", "b", 2.0)
        .offset_faces("off", "h", &[0], offset_d)
        .move_faces("mov", "off", [1], [derived_dx, 0.0, 1.5])
        .defeature("df", "mov", "holes", [])
        .heal("hl", "df", 1e-3, 1e-6, true, true);
    for i in 0..2 {
        part = part.offset_faces(&format!("loop_off_{i}"), "hl", [0], 0.5);
    }
    part
}
"#;

    let evaluated = eval_rust_dsl(source).expect("eval m5_part");
    let cmds: Vec<&str> = evaluated
        .document
        .program
        .iter()
        .map(|r| r.command.as_str())
        .collect();
    assert_eq!(
        cmds,
        vec![
            "doc.create_body",
            "doc.cut_hole",
            OFFSET_FACES,
            MOVE_FACES,
            DEFEATURE,
            HEAL,
            OFFSET_FACES,
            OFFSET_FACES,
        ]
    );

    // Record 2 (offset_faces): distance -> SingleVar (`offset_d = 2.5`)
    let off_dist = evaluated.binding(2, "distance").expect("offset distance");
    assert!(matches!(off_dist, AstOwnership::SingleVar { .. }));
    let rewritten = rewrite_ast_binding(source, off_dist, 4.0).expect("rewrite SingleVar");
    let re_eval = eval_rust_dsl(&rewritten).expect("re-eval rewritten");
    assert_eq!(re_eval.document.program[2].params["distance"], 4.0);
    assert_eq!(re_eval.document.program[3].params["translation"][0], 8.0);

    // Record 3 (move_faces): translation[0] -> FormulaLocked (`derived_dx = offset_d * 2.0`)
    let mov_dx = evaluated
        .binding(3, "translation[0]")
        .expect("translation[0]");
    assert!(matches!(mov_dx, AstOwnership::FormulaLocked { .. }));
    assert!(matches!(
        rewrite_ast_binding(source, mov_dx, 9.0),
        Err(EditError::FormulaLocked { .. })
    ));

    // Record 3 (move_faces): translation[2] -> DirectLiteral (`1.5`)
    let mov_dz = evaluated
        .binding(3, "translation[2]")
        .expect("translation[2]");
    assert!(matches!(mov_dz, AstOwnership::DirectLiteral { .. }));
    let rewritten_dz = rewrite_ast_binding(source, mov_dz, 3.25).expect("rewrite DirectLiteral");
    let re_eval_dz = eval_rust_dsl(&rewritten_dz).expect("re-eval DirectLiteral");
    assert_eq!(
        re_eval_dz.document.program[3].params["translation"][2],
        3.25
    );

    // Record 5 (heal): sew_tolerance -> DirectLiteral (`1e-3`)
    let sew_tol = evaluated
        .binding(5, "sew_tolerance")
        .expect("sew_tolerance");
    assert!(matches!(sew_tol, AstOwnership::DirectLiteral { .. }));
    let rewritten_sew = rewrite_ast_binding(source, sew_tol, 0.005).expect("rewrite sew_tolerance");
    let re_eval_sew = eval_rust_dsl(&rewritten_sew).expect("re-eval sew_tolerance");
    assert_eq!(
        re_eval_sew.document.program[5].params["sew_tolerance"],
        0.005
    );

    // Record 6 (loop): distance -> LoopLocked
    let loop_dist = evaluated.binding(6, "distance").expect("loop distance");
    assert!(matches!(loop_dist, AstOwnership::LoopLocked { .. }));
    assert!(matches!(
        rewrite_ast_binding(source, loop_dist, 1.0),
        Err(EditError::LoopLocked { .. })
    ));

    // Overrides via eval_rust_dsl_with_overrides
    let mut overrides = BTreeMap::new();
    overrides.insert("offset_d".to_owned(), 6.0);
    let overridden = eval_rust_dsl_with_overrides(source, &overrides).expect("eval with overrides");
    assert_eq!(overridden.document.program[2].params["distance"], 6.0);
    assert_eq!(
        overridden.document.program[3].params["translation"][0],
        12.0
    );

    // Invalid DSL M5 arguments return DslEvalError cleanly without panicking
    let empty_faces = r#"use cadio_design::Part;
pub fn bad() -> Part {
    Part::new("bad").box_("b", 10.0, 10.0, 5.0, 5.0).offset_faces("o", "b", [], 1.0)
}"#;
    assert!(eval_rust_dsl(empty_faces).is_err());

    let bad_mode = r#"use cadio_design::Part;
pub fn bad() -> Part {
    Part::new("bad").box_("b", 10.0, 10.0, 5.0, 5.0).defeature("d", "b", "unknown", [])
}"#;
    assert!(eval_rust_dsl(bad_mode).is_err());

    let neg_sew = r#"use cadio_design::Part;
pub fn bad() -> Part {
    Part::new("bad").box_("b", 10.0, 10.0, 5.0, 5.0).heal("h", "b", -1.0, 1e-6, true, true)
}"#;
    assert!(eval_rust_dsl(neg_sew).is_err());
}

#[test]
fn lift_document_round_trips_all_m5_commands_and_tokenizes_contiguously() {
    let original = Part::new("m5_lift")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .cut_hole("h", "b", 2.0)
        .offset_faces("off", "h", [0], 1.5)
        .move_faces("mov", "off", [1], [1.0, -0.5, 2.0])
        .feature(
            "rf",
            Command::ReplaceFace(ReplaceFaceParams {
                id: "m5_lift/mov".to_owned(),
                face: 0,
                surface: ReplaceSurface::Plane {
                    origin: [0.0, 0.0, 7.0],
                    normal: [0.0, 0.0, 1.0],
                },
                sense: Sense::Forward,
                name: None,
            }),
        )
        .expect("unique")
        .delete_faces("del", "rf", [0])
        .defeature_holes("df_h", "del")
        .defeature_chamfers("df_c", "df_h")
        .defeature_pockets("df_p", "df_c")
        .defeature_faces("df_f", "df_p", [2, 3])
        .feature(
            "df_tol",
            Command::Defeature(DefeatureParams {
                id: "m5_lift/df_f".to_owned(),
                mode: DefeatureMode::Holes,
                faces: Vec::new(),
                linear_tolerance: Some(1e-4),
                angular_tolerance: Some(1e-3),
                name: Some("fine_holes".to_owned()),
            }),
        )
        .expect("unique")
        .heal("hl", "df_tol", 1e-3, 1e-6, true, true)
        .feature(
            "hl_named",
            Command::Heal(HealParams {
                id: "m5_lift/hl".to_owned(),
                sew_tolerance: 2e-3,
                min_edge_length: 5e-6,
                resync_pcurves: false,
                fix_orientation: true,
                preset: None,
                name: Some("explicit_heal".to_owned()),
            }),
        )
        .expect("unique");

    let doc = original.program(Unit::Millimetre);
    let lifted = lift_document(&doc);
    assert!(
        lifted.is_complete(),
        "expected zero UnliftedRecords, got {:?}",
        lifted.unlifted
    );

    // Every emitted record must have LiftedLineLink provenance
    for (idx, record) in doc.program.iter().enumerate() {
        assert!(
            lifted.line_links.iter().any(|l| l.record_index == idx),
            "missing LiftedLineLink for record {idx} ({})",
            record.command
        );
    }

    // Literal links must align with source slices and preserve small tolerances (1e-6)
    let tokens = assert_contiguous_tokens(&lifted.source);
    for link in &lifted.literal_links {
        assert_eq!(&lifted.source[link.byte_start..link.byte_end], link.literal);
        let num_start = if link.literal.starts_with('-') {
            link.byte_start + 1
        } else {
            link.byte_start
        };
        assert!(
            tokens.iter().any(|t| t.kind == DslTokenKind::Number
                && t.start == num_start
                && t.end == link.byte_end),
            "expected Number token for literal `{}` at {}..{}",
            link.literal,
            link.byte_start,
            link.byte_end
        );
    }

    // Re-evaluate lifted source through eval_rust_dsl and compare commands + key tolerances
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted M5 source");
    let orig_cmds: Vec<&str> = doc.program.iter().map(|r| r.command.as_str()).collect();
    let re_cmds: Vec<&str> = re_eval
        .document
        .program
        .iter()
        .map(|r| r.command.as_str())
        .collect();
    assert_eq!(orig_cmds, re_cmds);
    assert_eq!(re_eval.document.program[4].command, REPLACE_FACE);
    assert_eq!(re_eval.document.program[11].command, HEAL);
    assert_eq!(re_eval.document.program[11].params["sew_tolerance"], 1e-3);
    assert_eq!(re_eval.document.program[11].params["min_edge_length"], 1e-6);
    assert_eq!(re_eval.document.program[12].params["min_edge_length"], 5e-6);

    // Verify dsl_tokens classifies M5 param types/enums as TypeOrBuilder cleanly
    let m5_snippet = r#"
use cadio_model::commands::{
    Command, DefeatureMode, DefeatureParams, DeleteFacesParams, HealParams,
    MoveFacesParams, OffsetFacesParams, ReplaceFaceParams, ReplaceSurface,
};
use cadio_model::Sense;
fn demo() {
    let _f = &[0, 1];
    let _v = [0.0, 0.0, 5.0];
    let _m = DefeatureMode::Holes;
    let _s = Sense::Forward;
    let _r = ReplaceSurface::Plane { origin: [0.0, 0.0, 0.0], normal: [0.0, 0.0, 1.0] };
    let _h = HealParams { id: "a".into(), sew_tolerance: 1e-3, min_edge_length: 1e-6, resync_pcurves: true, fix_orientation: false, preset: None, name: None };
}
"#;
    let snippet_tokens = assert_contiguous_tokens(m5_snippet);
    let types: Vec<&str> = snippet_tokens
        .iter()
        .filter(|t| t.kind == DslTokenKind::TypeOrBuilder)
        .map(|t| t.slice(m5_snippet))
        .collect();
    for expected in [
        "Command",
        "DefeatureMode",
        "DefeatureParams",
        "DeleteFacesParams",
        "HealParams",
        "MoveFacesParams",
        "OffsetFacesParams",
        "ReplaceFaceParams",
        "ReplaceSurface",
        "Sense",
        "Holes",
        "Forward",
        "Plane",
    ] {
        assert!(
            types.contains(&expected),
            "missing TypeOrBuilder `{expected}`"
        );
    }
}
