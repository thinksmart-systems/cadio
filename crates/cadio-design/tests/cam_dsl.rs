//! Integration tests for `cadio-design::cam` Rust DSL builders, `eval_rust_dsl`,
//! lossless `lift_document` round-trip, and upfront refusal of invalid CAM setups.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use cadio_design::{
    CamSetup, CamWorkPlane, Manifest, Part, RotaryConvention, ToolSpec, emit, eval_rust_dsl,
    lift_document,
};
use cadio_model::{Plane, Point3, Unit, Vector3};

#[test]
fn cam_dsl_builders_eval_and_lift_roundtrip_losslessly_across_all_six_ops() {
    let flat = ToolSpec::flat_end_mill(1, 6.0, 20.0, 12_000.0, 800.0, 250.0);
    let ball = ToolSpec::ball_end_mill(2, 8.0, 25.0, 16_000.0, 1_200.0, 300.0);
    let drill = ToolSpec::drill(3, 5.0, 30.0, 3_000.0, 180.0);

    let tilted = CamWorkPlane::from_plane(Plane::new(
        Point3::new(0.0, 0.0, 10.0),
        Vector3::new(0.0, -0.5, 0.866_025_403_784_438_6),
        Vector3::new(1.0, 0.0, 0.0),
    ));

    let part = Part::new("bracket")
        .box_("stock", 60.0, 40.0, 10.0, 10.0)
        .cam_toolpath(
            "op_face",
            CamSetup::facing(flat.clone(), 12.0, 10.0, 4.0, 1.0)
                .named("Top Face")
                .on_body("stock"),
        )
        .cam_toolpath(
            "op_pocket",
            CamSetup::pocket_25d(flat.clone(), 7, 3.0, 2.0, 0.2).on_body("stock"),
        )
        .cam_toolpath(
            "op_contour",
            CamSetup::contour_25d(flat.clone(), 6, 10.0, 2.5, true).on_body("stock"),
        )
        .cam_toolpath(
            "op_drill",
            CamSetup::drill_cycle(drill, vec![12, 14], Some(3.0), 12.0).on_body("stock"),
        )
        .cam_toolpath(
            "op_ball",
            CamSetup::ball_end_3axis(ball, vec![6], 0.02, 2.5)
                .safe_z_mm(15.0)
                .on_body("stock"),
        )
        .cam_toolpath(
            "op_idx5",
            CamSetup::indexed_5axis(
                tilted,
                RotaryConvention::Ab,
                CamSetup::facing(flat, 12.0, 10.0, 4.0, 1.0).on_body("stock"),
            ),
        );

    let manifest =
        Manifest::parse("[project]\nname = \"bracket\"\nunits = \"mm\"\n").expect("manifest");
    let doc = emit(&[part], &manifest);
    assert_eq!(doc.program.len(), 7);

    // Lift to Rust DSL -> must have zero unlifted records!
    let lifted = lift_document(&doc);
    assert!(
        lifted.unlifted.is_empty(),
        "expected lossless lift, got unlifted: {:?}",
        lifted.unlifted
    );

    // Re-evaluate lifted Rust DSL -> must produce bit-identical `.cadio` program records!
    let re_eval = eval_rust_dsl(&lifted.source).expect("re-evaluate lifted CAM DSL");
    assert_eq!(re_eval.document.program.len(), doc.program.len());
    for (orig, re) in doc.program.iter().zip(re_eval.document.program.iter()) {
        assert_eq!(orig.command, re.command);
        assert_eq!(orig.params, re.params);
    }

    // End-to-end RS-274 G-code byte identity across the lifted + re-evaluated `Facing` setup!
    let body = cadio_kernel::extrude(
        &cadio_model::Profile::rectangle(60.0, 40.0),
        cadio_kernel::Limit::offset(10.0),
        cadio_kernel::Limit::offset(10.0),
        cadio_model::Tolerance::default(),
    )
    .expect("stock body");
    let orig_params: cadio_model::commands::GenerateToolpathParams =
        serde_json::from_value(doc.program[1].params.clone()).expect("orig facing params");
    let re_params: cadio_model::commands::GenerateToolpathParams =
        serde_json::from_value(re_eval.document.program[1].params.clone())
            .expect("re-eval facing params");
    let make_req =
        |p: &cadio_model::commands::GenerateToolpathParams| cadio_kernel::cam::CamRequest {
            id: "cam_roundtrip".to_owned(),
            name: p.name.clone().unwrap_or_else(|| "op_face".to_owned()),
            body_id: "stock".to_owned(),
            tool: p.tool.clone(),
            operation: p.operation.clone(),
            unit: Unit::Millimetre,
            safe_z_mm: p.safe_z_mm,
            gouge_tolerance_mm: p.gouge_tolerance_mm,
        };
    let tp_orig = cadio_kernel::cam::generate_toolpath(&body, &make_req(&orig_params))
        .expect("orig facing toolpath");
    let tp_re = cadio_kernel::cam::generate_toolpath(&body, &make_req(&re_params))
        .expect("re-eval facing toolpath");
    let gcode_orig = cadio_exchange::gcode::rs274_text(
        &[&tp_orig],
        cadio_exchange::gcode::GcodeOptions::default(),
    )
    .expect("orig gcode");
    let gcode_re = cadio_exchange::gcode::rs274_text(
        &[&tp_re],
        cadio_exchange::gcode::GcodeOptions::default(),
    )
    .expect("re-eval gcode");
    assert_eq!(
        gcode_orig.as_bytes(),
        gcode_re.as_bytes(),
        "lifted + re-evaluated DSL must emit byte-identical RS-274 G-code"
    );
}

#[test]
fn invalid_cam_dsl_parameters_refuse_before_lowering() {
    // 1. Typed builder refusal on non-positive tool diameter.
    let bad_dia = ToolSpec::flat_end_mill(1, 0.0, 20.0, 12_000.0, 800.0, 250.0);
    let err = Part::new("p")
        .box_on("b", "xy", 20.0, 20.0, 5.0, 5.0)
        .try_cam_toolpath("bad_op", CamSetup::facing(bad_dia, 7.0, 5.0, 3.0, 1.0))
        .expect_err("zero tool diameter must refuse before lowering");
    assert_eq!(err.feature, "bad_op");
    assert!(err.to_string().contains("diameter_mm"));

    // 2. `eval_rust_dsl` refusal on non-positive feed rate.
    let bad_dsl = r#"
use cadio_design::{CamSetup, Part, ToolSpec};
pub fn p() -> Part {
    Part::new("p")
        .box_on("b", "xy", 20.0, 20.0, 5.0, 5.0)
        .cam_toolpath(
            "bad_feed",
            CamSetup::facing(ToolSpec::flat_end_mill(1, 6.0, 20.0, 12000.0, 0.0, 250.0), 7.0, 5.0, 3.0, 1.0)
        )
}
"#;
    let dsl_err = eval_rust_dsl(bad_dsl).expect_err("zero feed_mm_min must refuse in DSL eval");
    assert!(
        dsl_err.message.contains("feed_mm_min"),
        "expected feed_mm_min diagnostic, got: {dsl_err}"
    );
}
