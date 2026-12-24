#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use cadio_design::{
    AstOwnership, Cache, DslTokenKind, LoftSection, Part, Plane, Sketch, SweepCurve, SweepOptions,
    eval_rust_dsl, lift_document, rewrite_ast_binding, tokenize_rust_dsl,
};
use cadio_kernel::mass;
use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, mesh_volume, tessellate};
use cadio_model::commands::{
    CHAMFER, DATUM_AXIS, DATUM_PLANE, DRAFT, FILLET, FILLET_VARIABLE, LOFT, SWEEP,
};
use cadio_model::{Body, Document, DocumentId, Record, Tolerance, Unit};
use serde_json::json;

fn body_metrics(body: &Body) -> (bool, f64) {
    validate(body).expect("body validates");
    let tris = tessellate(body, Tolerance::default()).expect("tessellate");
    (is_closed(&tris), mesh_volume(&tris))
}

#[test]
fn datum_plane_and_axis_lower_build_and_invalidate_cache() {
    let part = Part::new("datums")
        .datum_plane_named("dp_top", "top_plane", "xy", 12.0)
        .datum_plane("dp_child", "top_plane", 6.0)
        .datum_plane_frame(
            "dp_frame",
            cadio_model::Plane::new(
                cadio_model::Point3::new(1.0, 2.0, 3.0),
                cadio_model::Vector3::new(0.0, 0.0, 1.0),
                cadio_model::Vector3::new(1.0, 0.0, 0.0),
            ),
        )
        .datum_axis("ax_z", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0])
        .datum_axis_named("ax_n", "my_axis", [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        .datum_axis_on("ax_from_plane", "top_plane")
        .box_on("b1", "top_plane", 10.0, 8.0, 1.0, 3.0)
        .sketch(
            "sk1",
            Sketch::on_datum("dp_child")
                .closed_loop([[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]])
                .extrude(5.0, 4.0),
        )
        .union("u", "b1", "sk1");

    let doc = part.try_program(Unit::Millimetre).expect("valid datum doc");
    assert_eq!(doc.program[0].command, DATUM_PLANE);
    assert!(
        doc.program[0].at.is_some(),
        "datum must carry SourceLocation"
    );
    assert_eq!(doc.program[3].command, DATUM_AXIS);
    assert!(
        doc.program[3].at.is_some(),
        "axis must carry SourceLocation"
    );

    let cache_dir = std::env::temp_dir().join(format!("cadio-m4-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache_dir);
    let cache = Cache::new(&cache_dir);

    let first = part.body_with(Some(&cache)).expect("build on datums");
    let (closed, vol) = body_metrics(&first.body);
    assert!(closed);
    assert!(vol > 0.0);
    assert!(first.rebuilt >= 3);

    let second = part.body_with(Some(&cache)).expect("warm cache");
    assert_eq!(second.reused, first.reused + first.rebuilt);
    assert_eq!(second.rebuilt, 0);

    // Changing the upstream datum offset must invalidate downstream features referencing it.
    let shifted = Part::new("datums")
        .datum_plane_named("dp_top", "top_plane", "xy", 13.0)
        .datum_plane("dp_child", "top_plane", 6.0)
        .datum_plane_frame(
            "dp_frame",
            cadio_model::Plane::new(
                cadio_model::Point3::new(1.0, 2.0, 3.0),
                cadio_model::Vector3::new(0.0, 0.0, 1.0),
                cadio_model::Vector3::new(1.0, 0.0, 0.0),
            ),
        )
        .datum_axis("ax_z", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0])
        .datum_axis_named("ax_n", "my_axis", [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        .datum_axis_on("ax_from_plane", "top_plane")
        .box_on("b1", "top_plane", 10.0, 8.0, 1.0, 3.0)
        .sketch(
            "sk1",
            Sketch::on_datum("dp_child")
                .closed_loop([[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]])
                .extrude(5.0, 4.0),
        )
        .union("u", "b1", "sk1");
    let third = shifted
        .body_with(Some(&cache))
        .expect("rebuild after datum move");
    assert!(third.rebuilt >= 3);
    assert!(body_metrics(&third.body).0);
    let _ = std::fs::remove_dir_all(&cache_dir);
}

#[test]
fn m4_builders_chamfer_fillet_chain_variable_draft_sweep_and_loft_build_closed_bodies() {
    let base_vol = 20.0 * 20.0 * 10.0;

    // Chamfer + chamfer_chain
    let chamfered = Part::new("chamfer_part")
        .box_("b", 20.0, 20.0, 0.05, 10.0)
        .chamfer("ch1", "b", [0], 1.5)
        .body()
        .expect("chamfer builds");
    let (ch_closed, ch_vol) = body_metrics(&chamfered);
    assert!(ch_closed);
    assert!(ch_vol < 20.0 * 20.0 * 10.05);

    let chain_chamfer = Part::new("chamfer_chain_part")
        .box_("b", 20.0, 20.0, 0.05, 10.0)
        .chamfer_chain("ch_chain", "b", 0, 1.2)
        .body()
        .expect("chamfer_chain builds");
    let (cc_closed, cc_vol) = body_metrics(&chain_chamfer);
    assert!(cc_closed);
    assert!(cc_vol < 20.0 * 20.0 * 10.05);

    // Extended fillet_chain (blend::fillet_edges + propagate_tangent_chain)
    let chain_fillet = Part::new("fillet_chain_part")
        .box_("b", 20.0, 20.0, 0.05, 10.0)
        .fillet_chain("fc", "b", 0, 1.5)
        .body()
        .expect("fillet_chain builds");
    let (fc_closed, fc_vol) = body_metrics(&chain_fillet);
    assert!(fc_closed);
    assert!(fc_vol < 20.0 * 20.0 * 10.05);

    // Variable-radius fillet
    let var_fillet = Part::new("var_fillet_part")
        .box_("b", 20.0, 20.0, 0.05, 10.0)
        .fillet_variable("fv", "b", 0, 1.0, 2.5)
        .body()
        .expect("fillet_variable builds");
    let (vf_closed, vf_vol) = body_metrics(&var_fillet);
    assert!(vf_closed);
    assert!(vf_vol < 20.0 * 20.0 * 10.05);

    // Draft on side faces using a datum plane + explicit pull direction
    let drafted = Part::new("draft_part")
        .datum_plane("base_p", "xy", 0.0)
        .box_("b", 20.0, 20.0, 0.05, 10.0)
        .draft("dr", "b", [0, 1, 2, 3], "base_p", [0.0, 0.0, 1.0], 5.0)
        .body()
        .expect("draft builds");
    let (dr_closed, dr_vol) = body_metrics(&drafted);
    assert!(dr_closed);
    assert!((dr_vol - base_vol).abs() > 1.0);

    // Sweep along analytic SweepCurve::Line with twist & end_scale (rounded rectangle so normals stay smooth)
    let r = 1.0_f64;
    let d = r * std::f64::consts::FRAC_1_SQRT_2;
    let swept = Part::new("sweep_part")
        .sketch(
            "prof",
            Sketch::on(Plane::XY)
                .closed_loop([
                    [-2.0, -3.0],
                    [2.0, -3.0],
                    [3.0, -2.0],
                    [3.0, 2.0],
                    [2.0, 3.0],
                    [-2.0, 3.0],
                    [-3.0, 2.0],
                    [-3.0, -2.0],
                ])
                .arc(1, [2.0 + d, -2.0 - d])
                .arc(3, [2.0 + d, 2.0 + d])
                .arc(5, [-2.0 - d, 2.0 + d])
                .arc(7, [-2.0 - d, -2.0 - d])
                .extrude(0.5, 0.5),
        )
        .sweep_with(
            "sw",
            "prof",
            SweepCurve::Line {
                start: [0.0, 0.0, 0.0],
                end: [0.0, 0.0, 16.0],
            },
            SweepOptions::new().twist_degrees(30.0).end_scale(0.6),
        )
        .body()
        .expect("sweep_with builds");
    validate(&swept).expect("swept body validates");
    let sw_mesh = tessellate(&swept, swept.tolerance).expect("tessellate sweep");
    assert!(is_closed(&sw_mesh));
    assert!(mass::volume(&swept) > 0.0);

    // Loft across positioned sketch feature + inline LoftSection on datum plane
    let lofted = Part::new("loft_part")
        .datum_plane("top_dp", "xy", 12.0)
        .sketch(
            "sec_bot",
            Sketch::on(Plane::XY)
                .closed_loop([[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]])
                .extrude(0.5, 0.5),
        )
        .loft_named(
            "lf",
            "taper_loft",
            [
                LoftSection::feature("sec_bot"),
                LoftSection::points([[-3.0, -3.0], [3.0, -3.0], [3.0, 3.0], [-3.0, 3.0]])
                    .on("top_dp"),
            ],
        )
        .body()
        .expect("loft builds");
    validate(&lofted).expect("loft body validates");
    let lf_mesh = tessellate(&lofted, lofted.tolerance).expect("tessellate loft");
    assert!(is_closed(&lf_mesh));
    let expected_frustum_vol = 12.0 * (100.0 + (100.0_f64 * 36.0).sqrt() + 36.0) / 3.0;
    let lf_vol = mass::volume(&lofted);
    assert!(
        (lf_vol - expected_frustum_vol).abs() < 1e-1,
        "loft volume {lf_vol} != expected {expected_frustum_vol}"
    );
}

#[test]
fn general_fuse_fallback_combines_curved_cylinder_and_box() {
    // Box (z in [-5, +5]) + cylinder (z in [-8, +8]) triggers KernelError::Unsupported
    // in solid_boolean::combine_bodies and falls back cleanly to cadio_kernel::fuse::general_fuse.
    let box_vol = 20.0 * 20.0 * 10.0;
    let union_body = Part::new("fuse_union")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .cylinder("c", 4.0, 16.0)
        .union("u", "b", "c")
        .body()
        .expect("union via general_fuse");
    let (u_closed, _) = body_metrics(&union_body);
    assert!(u_closed);
    let u_vol = mass::volume(&union_body);
    assert!(
        u_vol > box_vol + 100.0,
        "union volume {u_vol} should exceed box volume {box_vol}"
    );

    let sub_body = Part::new("fuse_diff")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .cylinder("c", 4.0, 16.0)
        .subtract("s", "b", "c")
        .body()
        .expect("subtract via general_fuse");
    let (s_closed, _) = body_metrics(&sub_body);
    assert!(s_closed);
    let s_vol = mass::volume(&sub_body);
    let expected_sub = box_vol - std::f64::consts::PI * 16.0 * 10.0;
    assert!(
        (s_vol - expected_sub).abs() < 1e-2,
        "subtract volume {s_vol} != expected {expected_sub}"
    );

    let inter_body = Part::new("fuse_inter")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .cylinder("c", 4.0, 16.0)
        .intersect("i", "b", "c")
        .body()
        .expect("intersect via general_fuse");
    let (i_closed, _) = body_metrics(&inter_body);
    assert!(i_closed);
    let i_vol = mass::volume(&inter_body);
    let expected_inter = std::f64::consts::PI * 16.0 * 10.0;
    assert!(
        (i_vol - expected_inter).abs() < 1e-2,
        "intersect volume {i_vol} != expected {expected_inter}"
    );
}

#[test]
fn eval_rust_dsl_and_strict_ast_ownership_work_across_m4_builders() {
    let source = r#"use cadio_design::{
    LoftSection, Part, Plane, Sketch, SweepCurve, SweepOptions, mm,
};

pub fn m4_demo() -> Part {
    let chamfer_dist = 1.25;
    let draft_angle = 4.0;
    let loft_h = chamfer_dist * 10.0;
    Part::new("m4_demo")
        .datum_plane("dp", "xy", loft_h)
        .datum_axis("ax", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0])
        .box_("b", 20.0, 20.0, 0.05, 10.0)
        .chamfer("ch", "b", [0], chamfer_dist)
        .fillet_variable("fv", "ch", 1, 0.8, 1.8)
        .draft("dr", "fv", [2, 3], "xy", [0.0, 0.0, 1.0], draft_angle)
        .sketch(
            "sk",
            Sketch::on(Plane::XY)
                .closed_loop([[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]])
                .extrude(0.5, 0.5),
        )
        .sweep_with(
            "sw",
            "sk",
            SweepCurve::Line {
                start: [0.0, 0.0, 0.0],
                end: [0.0, 0.0, 12.0],
            },
            SweepOptions::new().twist_degrees(25.0).end_scale(0.75),
        )
        .loft(
            "lf",
            [
                LoftSection::points([[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]]),
                LoftSection::points([[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]])
                    .on("dp"),
            ],
        )
}
"#;

    let evaluated = eval_rust_dsl(source).expect("eval m4_demo");
    let cmds: Vec<&str> = evaluated
        .document
        .program
        .iter()
        .map(|r| r.command.as_str())
        .collect();
    assert_eq!(
        cmds,
        vec![
            DATUM_PLANE,
            DATUM_AXIS,
            "doc.create_body",
            CHAMFER,
            FILLET_VARIABLE,
            DRAFT,
            "doc.create_profile",
            SWEEP,
            LOFT,
        ]
    );

    // Record 0: datum_plane offset is derived (`loft_h = chamfer_dist * 10.0`) => FormulaLocked
    let dp_offset = evaluated.binding(0, "offset").expect("dp offset");
    assert!(matches!(dp_offset, AstOwnership::FormulaLocked { .. }));
    assert!(rewrite_ast_binding(source, dp_offset, 20.0).is_err());

    // Record 3: chamfer distance comes from `let chamfer_dist = 1.25` => SingleVar (writable)
    let ch_dist = evaluated.binding(3, "distance").expect("chamfer distance");
    assert!(matches!(ch_dist, AstOwnership::SingleVar { .. }));
    let rewritten = rewrite_ast_binding(source, ch_dist, 1.75).expect("rewrite SingleVar");
    let re_eval = eval_rust_dsl(&rewritten).expect("re-eval rewritten");
    assert_eq!(re_eval.document.program[3].params["distance"], 1.75);
    assert_eq!(re_eval.document.program[0].params["offset"], 17.5);

    // Record 4: fillet_variable r0 is a DirectLiteral (`0.8`) => writable
    let fv_r0 = evaluated.binding(4, "r0").expect("fillet_variable r0");
    assert!(matches!(fv_r0, AstOwnership::DirectLiteral { .. }));
    let rewritten_r0 = rewrite_ast_binding(source, fv_r0, 1.1).expect("rewrite DirectLiteral");
    let re_eval_r0 = eval_rust_dsl(&rewritten_r0).expect("re-eval DirectLiteral");
    assert_eq!(re_eval_r0.document.program[4].params["r0"], 1.1);

    // Record 5: draft angle_degrees comes from `let draft_angle = 4.0` => SingleVar
    let dr_ang = evaluated.binding(5, "angle_degrees").expect("draft angle");
    assert!(matches!(dr_ang, AstOwnership::SingleVar { .. }));

    // Record 7: sweep end_scale is a DirectLiteral (`0.75`)
    let sw_scale = evaluated.binding(7, "end_scale").expect("sweep end_scale");
    assert!(matches!(sw_scale, AstOwnership::DirectLiteral { .. }));
}

#[test]
fn eval_rust_dsl_supports_command_m4_variants_and_plane_direction_refs() {
    let source = r#"use cadio_design::{Part, Plane, Sketch};
use cadio_model::commands::{
    Command, DirectionRef, DraftParams, ExplicitPlane, FilletParams, PlaneRef, SweepCurve,
    SweepParams, SweepPath,
};

pub fn cmd_part() -> Part {
    Part::new("cmd_part")
        .box_("b", 16.0, 16.0, 0.05, 8.0)
        .feature(
            "f_chain",
            Command::Fillet(FilletParams {
                id: "cmd_part/b".to_owned(),
                edges: None,
                edge_ids: None,
                seed_edge: Some(0),
                tangent_chain: true,
                angle_tolerance: Some(0.1),
                radius: 1.0,
                ..Default::default()
            }),
        )
        .expect("unique")
        .feature(
            "dr_exp",
            Command::Draft(DraftParams {
                id: "cmd_part/f_chain".to_owned(),
                faces: vec![2],
                face_ids: None,
                neutral_plane: PlaneRef::Explicit(ExplicitPlane {
                    origin: [0.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    x_axis: None,
                }),
                pull_direction: DirectionRef::Vector([0.0, 0.0, 1.0]),
                angle_degrees: 3.5,
                unit: None,
                selector: None,
            }),
        )
        .expect("unique")
        .sketch(
            "sk",
            Sketch::on(Plane::XY)
                .closed_loop([[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]])
                .extrude(0.5, 0.5),
        )
        .feature(
            "sw_cmd",
            Command::Sweep(SweepParams {
                profile: Some("cmd_part/sk".to_owned()),
                path: Some(SweepPath::Curve(Box::new(SweepCurve::Line {
                    start: [0.0, 0.0, 0.0],
                    end: [0.0, 0.0, 10.0],
                }))),
                twist_degrees: Some(15.0),
                end_scale: 0.9,
                ..Default::default()
            }),
        )
        .expect("unique")
}
"#;
    let evaluated = eval_rust_dsl(source).expect("eval command variants");
    assert_eq!(evaluated.document.program[1].command, FILLET);
    assert_eq!(evaluated.document.program[1].params["tangent_chain"], true);
    assert_eq!(evaluated.document.program[2].command, DRAFT);
    assert_eq!(evaluated.document.program[4].command, SWEEP);
}

#[test]
fn lift_document_round_trips_all_m4_commands_and_tokenizes_contiguously() {
    let original = Part::new("m4_lift")
        .datum_plane_named("dp", "offset_top", "xy", 10.0)
        .datum_axis("ax", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0])
        .box_on("b_on", "offset_top", 12.0, 12.0, 0.05, 6.0)
        .chamfer("ch", "b_on", [0, 1], 0.8)
        .chamfer_chain("chc", "ch", 2, 0.6)
        .fillet_chain("fc", "chc", 3, 0.7)
        .fillet_variable("fv", "fc", 0, 0.5, 1.0)
        .draft("dr", "fv", [2, 3], "offset_top", [0.0, 0.0, 1.0], 3.0)
        .sketch(
            "sk",
            Sketch::on_datum("offset_top")
                .closed_loop([[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]])
                .extrude(0.5, 0.5),
        )
        .sweep_with(
            "sw",
            "sk",
            SweepCurve::Line {
                start: [0.0, 0.0, 10.0],
                end: [0.0, 0.0, 22.0],
            },
            SweepOptions::new().twist_degrees(20.0).end_scale(0.8),
        )
        .loft(
            "lf",
            [
                LoftSection::feature("sk"),
                LoftSection::points([[-1.5, -1.5], [1.5, -1.5], [1.5, 1.5], [-1.5, 1.5]])
                    .on("xy")
                    .at(20.0),
            ],
        );

    let doc = original.program(Unit::Millimetre);
    let lifted = lift_document(&doc);
    assert!(
        lifted.is_complete(),
        "expected complete lift for M4 part, unlifted: {:?}",
        lifted.unlifted
    );
    assert!(!lifted.line_links.is_empty());
    assert!(!lifted.literal_links.is_empty());

    // Tokenizer must produce contiguous 0..source.len() spans and classify M4 builders as TypeOrBuilder.
    let tokens = tokenize_rust_dsl(&lifted.source);
    assert_eq!(tokens.first().expect("first").start, 0);
    assert_eq!(tokens.last().expect("last").end, lifted.source.len());
    let mut cursor = 0usize;
    for tok in &tokens {
        assert_eq!(tok.start, cursor);
        cursor = tok.end;
    }
    let types: Vec<&str> = tokens
        .iter()
        .filter(|t| t.kind == DslTokenKind::TypeOrBuilder)
        .map(|t| t.slice(&lifted.source))
        .collect();
    for expected in [
        "Part",
        "Sketch",
        "SweepCurve",
        "SweepOptions",
        "LoftSection",
    ] {
        assert!(
            types.contains(&expected),
            "missing TypeOrBuilder `{expected}` in lifted source:\n{}",
            lifted.source
        );
    }

    // Re-evaluate lifted source through eval_rust_dsl and compare command sequence.
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted M4 source");
    let orig_cmds: Vec<&str> = doc.program.iter().map(|r| r.command.as_str()).collect();
    let re_cmds: Vec<&str> = re_eval
        .document
        .program
        .iter()
        .map(|r| r.command.as_str())
        .collect();
    assert_eq!(orig_cmds, re_cmds);

    // Also confirm legacy `doc.sweep { on, path }` polyline stays unlifted (backward compat).
    let doc_id = DocumentId::new("legacy_sweep").expect("valid doc id");
    let mut legacy_doc = Document::new(doc_id, "legacy_sweep", Unit::Millimetre);
    legacy_doc.push(Record::new(
        "p1",
        "doc.create_profile",
        json!({ "points": [[0.0, 0.0], [5.0, 0.0], [5.0, 5.0], [0.0, 5.0]] }),
    ));
    legacy_doc.push(Record::new(
        "sw_legacy",
        "doc.sweep",
        json!({ "on": "p1", "path": [[0.0, 0.0, 0.0], [0.0, 0.0, 10.0]] }),
    ));
    let legacy_lifted = lift_document(&legacy_doc);
    assert!(!legacy_lifted.is_complete());
    assert_eq!(legacy_lifted.unlifted.len(), 1);
    assert_eq!(legacy_lifted.unlifted[0].command, "doc.sweep");
}

#[test]
fn hollow_pipes_and_torus_tube_evaluate_via_fluent_builder_dsl_and_lift() {
    let spine = SweepCurve::Circle {
        centre: [0.0, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
        x_axis: None,
        radius: 20.0,
        start: 0.0,
        span: std::f64::consts::FRAC_PI_2,
    };

    // 1. Fluent Part API
    let header_part = Part::new("exhaust_h").sweep(
        "header",
        cadio_design::Profile::annulus(4.0, 3.0),
        spine.clone(),
    );
    let collector_part = Part::new("exhaust_c").torus_tube("collector", 50.0, 8.0, 6.5);
    let header_body = header_part
        .body_with(None)
        .expect("evaluate fluent hollow pipe")
        .body;
    let collector_body = collector_part
        .body_with(None)
        .expect("evaluate fluent hollow torus")
        .body;
    let expected_header = 20.0 * std::f64::consts::FRAC_PI_2 * std::f64::consts::PI * (16.0 - 9.0);
    let expected_collector =
        2.0 * std::f64::consts::PI * std::f64::consts::PI * 50.0 * (64.0 - 42.25);
    let header_vol = mass::volume(&header_body);
    let collector_vol = mass::volume(&collector_body);
    assert!(
        (header_vol - expected_header).abs() / expected_header < 2e-2,
        "header vol {header_vol} vs {expected_header}"
    );
    assert!(
        (collector_vol - expected_collector).abs() < 1e-6,
        "collector vol {collector_vol} vs {expected_collector}"
    );

    // 2. Imperative Part::build API
    let built_pipe = Part::build("exhaust_bp", |p| {
        p.sweep("header", cadio_design::Profile::annulus(4.0, 3.0), spine);
    });
    let built_ring = Part::build("exhaust_br", |p| {
        p.torus_tube("collector", 50.0, 8.0, 6.5);
    });
    let (pipe_closed, _) = body_metrics(&built_pipe.body_with(None).expect("built pipe").body);
    let (ring_closed, _) = body_metrics(&built_ring.body_with(None).expect("built ring").body);
    assert!(pipe_closed);
    assert!(ring_closed);

    // 3. eval_rust_dsl parsing and evaluation for both fluent and Part::build
    let source = r#"use cadio_design::{Part, Profile, SweepCurve, SweepOptions, UnitExt};

pub fn header_part() -> Part {
    Part::new("header_part")
        .sweep(
            "h",
            Profile::annulus(4.0.mm(), 3.0.mm()),
            SweepCurve::Circle {
                centre: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                radius: 20.0,
                start: 0.0,
                span: 1.5707963267948966,
            },
        )
        .sweep_with(
            "h2",
            Profile::annulus(4.0.mm(), 3.0.mm()),
            SweepCurve::Line {
                start: [0.0, 0.0, 0.0],
                end: [0.0, 0.0, 15.0],
            },
            SweepOptions::new().end_scale(0.85),
        )
        .torus_tube("ring", 50.0.mm(), 8.0.mm(), 6.5.mm())
}
"#;
    let evaluated = eval_rust_dsl(source).expect("eval hollow DSL");
    assert_eq!(evaluated.document.program.len(), 3);
    assert_eq!(evaluated.document.program[0].command, SWEEP);
    assert_eq!(evaluated.document.program[0].params["inner_radius"], 3.0);
    assert_eq!(evaluated.document.program[1].command, SWEEP);
    assert_eq!(evaluated.document.program[1].params["inner_radius"], 3.0);
    assert_eq!(evaluated.document.program[1].params["end_scale"], 0.85);
    assert_eq!(evaluated.document.program[2].command, cadio_design::TORUS);
    assert_eq!(evaluated.document.program[2].params["inner_radius"], 6.5);

    // 4. Lift round-trip for torus_tube
    let ring_part = Part::new("ring_only").torus_tube("ring", 50.0, 8.0, 6.5);
    let doc = ring_part
        .try_program(Unit::Millimetre)
        .expect("torus_tube program");
    let lifted = lift_document(&doc);
    assert!(lifted.is_complete(), "unlifted: {:?}", lifted.unlifted);
    assert!(
        lifted.source.contains(".torus_tube("),
        "expected .torus_tube in lifted source:\n{}",
        lifted.source
    );
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted torus_tube");
    assert_eq!(re_eval.document.program[0].params["inner_radius"], 6.5);
}

#[test]
fn sweep_curve_arc_xy_starts_at_positive_x_in_rust_and_dsl() {
    use cadio_design::SweepCurveExt;
    use std::f64::consts::FRAC_PI_2;

    let arc = SweepCurve::arc_xy([0.0, 0.0, -44.0], 78.0, 0.0, FRAC_PI_2);
    let def = arc.to_curve_def().expect("arc_xy to CurveDef");
    let start_pt = def.point_at(0.0);
    let end_pt = def.point_at(1.0);
    assert!((start_pt.x - 78.0).abs() < 1e-9 && start_pt.y.abs() < 1e-9);
    assert!(end_pt.x.abs() < 1e-9 && (end_pt.y - 78.0).abs() < 1e-9);

    let source = r#"use cadio_design::prelude::*;

pub fn arc_pipe() -> Part {
    Part::new("arc_pipe").sweep(
        "pipe",
        Profile::annulus(5.6.mm(), 4.2.mm()),
        SweepCurve::arc_xy([0.0, 0.0, 0.0], 78.0, 0.0, 90.0_f64.to_radians()),
    )
}
"#;
    let evaluated = eval_rust_dsl(source).expect("eval arc_xy DSL");
    let spine: SweepCurve =
        serde_json::from_value(evaluated.document.program[0].params["spine"].clone())
            .expect("deserialize spine");
    let eval_def = spine.to_curve_def().expect("DSL spine to CurveDef");
    let dsl_start = eval_def.point_at(0.0);
    assert!(
        (dsl_start.x - 78.0).abs() < 1e-9 && dsl_start.y.abs() < 1e-9,
        "DSL arc_xy start should be at +X (78, 0, 0), got {dsl_start:?}"
    );

    let lifted_part = Part::new("arc_lift")
        .sketch(
            "prof",
            Sketch::xy()
                .closed_loop([[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]])
                .extrude(0.5, 0.5),
        )
        .sweep("pipe", "prof", arc);
    let lift_doc = lifted_part
        .try_program(Unit::Millimetre)
        .expect("arc_lift program");
    let lifted = lift_document(&lift_doc);
    assert!(lifted.is_complete(), "unlifted: {:?}", lifted.unlifted);
    assert!(lifted.source.contains("x_axis: Some("));
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-eval lifted arc_xy");
    assert_eq!(
        re_eval.document.program[1].params["spine"],
        lift_doc.program[1].params["spine"]
    );
}
